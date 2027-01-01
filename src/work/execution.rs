use super::*;
impl Obstacle {
    pub(super) fn validate(&self) -> Result<()> {
        match self {
            Self::InputRequired { question } => text(question),
            Self::External {
                reason,
                resolution_condition,
            } => {
                text(reason)?;
                text(resolution_condition)
            }
        }
    }
}

impl Work<'_, '_> {
    pub(super) async fn knowledge(&mut self, key: &str) -> Result<()> {
        ensure!(valid_key(key), "invalid_key");
        self.access.need(key, Level::Read)?;
        let n: i64 = query_scalar(
            "SELECT COUNT(*) FROM knowledge WHERE project_id=$1 AND doc_key=$2 AND archived=0",
        )
        .bind(self.p)
        .bind(key)
        .fetch_one(&mut **self.tx)
        .await?;
        ensure!(n == 1, "resource_unavailable");
        Ok(())
    }
    pub(super) async fn materials(&mut self, m: &[Material]) -> Result<()> {
        ensure!(
            m.len() <= 100 && serde_json::to_vec(m)?.len() <= 131072,
            "invalid_materials"
        );
        for x in m {
            let label = match x {
                Material::Knowledge { key, label } => {
                    self.knowledge(key).await?;
                    label
                }
                Material::Work { item, label } => {
                    self.load(*item).await?;
                    label
                }
                Material::Url { url, label } => {
                    ensure!(
                        valid_text(url, 4096)
                            && url::Url::parse(url).is_ok_and(|u| matches!(
                                u.scheme(),
                                "http" | "https"
                            ) && u.has_host()
                                && u.username().is_empty()
                                && u.password().is_none()),
                        "invalid_url"
                    );
                    label
                }
            };
            ensure!(
                label.as_ref().is_none_or(|s| valid_text(s, 512)),
                "invalid_label"
            );
        }
        Ok(())
    }
    async fn open(
        &mut self,
        t: &mut Task,
        mut data: Value,
        dep: Option<i64>,
        previous: Option<String>,
    ) -> Result<String> {
        let bid = id();
        data["blockerId"] = json!(bid);
        data["previousBlockerId"] = json!(previous);
        data["actorId"] = json!(self.actor);
        data["cycleId"] = json!(t.cycle_id);
        data["at"] = json!(self.at);
        query(
            "INSERT INTO work_blockers(project_id,item,blocker_id,cycle_id,seq,dependency,kind,data)
             SELECT $1,$2,$3,$4,COALESCE(MAX(seq),0)+1,$5,$6,$7
             FROM work_blockers
             WHERE project_id=$1 AND item=$2",
        )
        .bind(self.p)
        .bind(t.item)
        .bind(&bid)
        .bind(&t.cycle_id)
        .bind(dep)
        .bind(data["type"].as_str().unwrap())
        .bind(data.to_string())
        .execute(&mut **self.tx)
        .await?;
        t.block();
        Ok(bid)
    }
    async fn resolve(&mut self, t: &Task, bid: &str, reason: &str) -> Result<()> {
        let data = json!({"actorId":self.actor,"at":self.at,"reason":reason});
        query(
            "UPDATE work_blockers
             SET resolution=$1
             WHERE project_id=$2 AND item=$3 AND blocker_id=$4 AND resolution IS NULL",
        )
        .bind(data.to_string())
        .bind(self.p)
        .bind(t.item)
        .bind(bid)
        .execute(&mut **self.tx)
        .await?;
        Ok(())
    }
    async fn pending_event(&mut self, t: &Task, kind: &str, data: Value) -> Result<()> {
        let mut current = t.clone();
        current.version += 1;
        self.event(&current, kind, data).await
    }
    pub(super) async fn sync(&mut self, t: &mut Task) -> Result<()> {
        let unmet: Vec<i64> = query_scalar(
            "SELECT target
             FROM work_dependencies d
             JOIN tasks t ON d.project_id=t.project_id AND d.target=t.item
             WHERE d.project_id=$1 AND d.item=$2 AND t.status<>'done'
             ORDER BY target",
        )
        .bind(self.p)
        .bind(t.item)
        .fetch_all(&mut **self.tx)
        .await?;
        let mut required: BTreeSet<_> = unmet.into_iter().collect();
        let active: Vec<(i64, String)> = query_as(
            "SELECT dependency,blocker_id
             FROM work_blockers
             WHERE project_id=$1 AND item=$2 AND dependency IS NOT NULL AND resolution IS NULL
             ORDER BY dependency",
        )
        .bind(self.p)
        .bind(t.item)
        .fetch_all(&mut **self.tx)
        .await?;
        for (dep, bid) in active {
            if !required.remove(&dep) {
                let linked: i64 = query_scalar(
                    "SELECT COUNT(*)
                     FROM work_dependencies
                     WHERE project_id=$1 AND item=$2 AND target=$3",
                )
                .bind(self.p)
                .bind(t.item)
                .bind(dep)
                .fetch_one(&mut **self.tx)
                .await?;
                let cause = if linked == 0 {
                    "dependency_removed"
                } else {
                    "dependency_done"
                };
                self.resolve(t, &bid, cause).await?;
                self.pending_event(
                    t,
                    "blocker_resolved",
                    json!({"blockerId":bid,"cause":cause}),
                )
                .await?;
            }
        }
        for dep in required {
            let previous: Option<String> = query_scalar(
                "SELECT blocker_id
                 FROM work_blockers
                 WHERE project_id=$1 AND item=$2 AND dependency=$3
                 ORDER BY seq DESC LIMIT 1",
            )
            .bind(self.p)
            .bind(t.item)
            .bind(dep)
            .fetch_optional(&mut **self.tx)
            .await?;
            let bid = self
                .open(
                    t,
                    json!({"type":"dependency","dependsOn":dep}),
                    Some(dep),
                    previous,
                )
                .await?;
            self.pending_event(
                t,
                "blocker_created",
                json!({"blockerId":bid,"dependsOn":dep}),
            )
            .await?;
        }
        Ok(())
    }
    pub(super) async fn blocker(
        &mut self,
        t: &mut Task,
        action: Blocker,
        created: &mut Option<String>,
    ) -> Result<(&'static str, Value)> {
        ensure!(!t.closed(), "task_closed");
        let old = t.status.clone();
        let mut details = json!(action);
        let event = match action {
            Blocker::Create {
                blocker,
                previous_blocker_id,
            } => {
                if let Some(bid) = &previous_blocker_id {
                    let n: i64 = query_scalar(
                        "SELECT COUNT(*)
                         FROM work_blockers
                         WHERE project_id=$1 AND item=$2 AND blocker_id=$3 AND resolution IS NOT NULL",
                    )
                    .bind(self.p)
                    .bind(t.item)
                    .bind(bid)
                    .fetch_one(&mut **self.tx)
                    .await?;
                    ensure!(n == 1, "invalid_previous_blocker");
                }
                blocker.validate()?;
                let bid = self
                    .open(t, json!(blocker), None, previous_blocker_id)
                    .await?;
                *created = Some(bid.clone());
                details["blockerId"] = json!(bid);
                "blocker_created"
            }
            Blocker::Answer { ref blocker_id, .. } | Blocker::Resolve { ref blocker_id, .. } => {
                let kind: Option<String> = query_scalar(
                    "SELECT kind
                     FROM work_blockers
                     WHERE project_id=$1 AND item=$2 AND blocker_id=$3
                     AND cycle_id=$4 AND resolution IS NULL",
                )
                .bind(self.p)
                .bind(t.item)
                .bind(blocker_id)
                .bind(&t.cycle_id)
                .fetch_optional(&mut **self.tx)
                .await?;
                let kind = kind.ok_or_else(|| crate::Error::from_code("blocker_unavailable"))?;
                ensure!(kind != "dependency", "automatic_blocker");
                if let Blocker::Answer {
                    ref body, resolve, ..
                } = action
                {
                    ensure!(kind == "input_required", "not_question");
                    text(body)?;
                    let answer = json!({"body":body,"at":self.at,"actorId":self.actor,"answerId":id(),"resolved":resolve});
                    query(
                        "INSERT INTO work_answers(project_id,item,blocker_id,seq,data)
                         SELECT $1,$2,$3,COALESCE(MAX(seq),0)+1,$4
                         FROM work_answers
                         WHERE project_id=$1 AND item=$2 AND blocker_id=$3",
                    )
                    .bind(self.p)
                    .bind(t.item)
                    .bind(blocker_id)
                    .bind(answer.to_string())
                    .execute(&mut **self.tx)
                    .await?;
                    if resolve {
                        self.resolve(t, blocker_id, body).await?;
                    }
                    "blocker_answered"
                } else {
                    let resolution = details["resolution"].as_str().unwrap();
                    text(resolution)?;
                    self.resolve(t, blocker_id, resolution).await?;
                    "blocker_resolved"
                }
            }
        };
        if t.status != old {
            t.outcome_version += 1;
        }
        Ok((event, details))
    }
    async fn report(&mut self, t: &mut Task, r: Report) -> Result<()> {
        text(&r.result)?;
        text(&r.verification)?;
        self.materials(&r.materials).await?;
        let rid = id();
        let mut data = json!(r);
        data["reportId"] = json!(rid);
        data["cycleId"] = json!(t.cycle_id);
        data["basisVersion"] = json!(t.basis_version);
        data["actorId"] = json!(self.actor);
        data["at"] = json!(self.at);
        data["version"] = json!(t.version + 1);
        let boundary: i64 = query_scalar("SELECT generation FROM projects WHERE project_id=$1")
            .bind(self.p)
            .fetch_one(&mut **self.tx)
            .await?;
        for (index, material) in r.materials.iter().enumerate() {
            if let Material::Knowledge { key, .. } = material {
                let (record, version, text_version, archived) =
                    crate::knowledge::binding_at(self.tx, self.p, key, boundary).await?;
                ensure!(!archived, "resource_unavailable");
                let pin = &mut data["materials"][index];
                pin["recordId"] = json!(record);
                pin["version"] = json!(version);
                pin["textVersion"] = json!(text_version);
            }
        }
        let basis = super::basis(self.tx, self.p, t).await?;
        query(
            "INSERT INTO work_reports(project_id,item,report_id,cycle_id,version,data,
             ordinal,basis_version,basis_snapshot,at_us,knowledge_seq)
             SELECT $1,$2,$3,$4,$5,$6,COALESCE(MAX(ordinal),0)+1,$7,$8,$9,$10
             FROM work_reports WHERE project_id=$1 AND item=$2",
        )
        .bind(self.p)
        .bind(t.item)
        .bind(&rid)
        .bind(&t.cycle_id)
        .bind(t.version + 1)
        .bind(data.to_string())
        .bind(t.basis_version)
        .bind(basis.to_string())
        .bind(self.at * 1000)
        .bind(boundary)
        .execute(&mut **self.tx)
        .await?;
        // Keep this witness on the creation event, outside all read projections.
        // A later submission of an existing report creates no new witness.
        self.report_hash = Some(integrity::report_hash(data, basis, boundary)?);
        t.result = Some(Outcome {
            state: "reported".into(),
            report_id: Some(rid),
            report_current: Some(true),
        });
        Ok(())
    }
    async fn graph_facts(&mut self, t: &Task, action: Action) -> Result<GraphFacts> {
        let mut facts = GraphFacts::default();
        if action.checks_dependencies() {
            facts.blockers = query_scalar(
                "SELECT COUNT(*) FROM work_blockers
                 WHERE project_id=$1 AND item=$2 AND resolution IS NULL",
            )
            .bind(self.p)
            .bind(t.item)
            .fetch_one(&mut **self.tx)
            .await?;
            // A lost blocker must never be mistaken for explicit resume.
            if facts.has_blockers() {
                return Ok(facts);
            }
            if t.status == "blocked" {
                let row = query(
                    "SELECT item,snapshot,last_seq,last_activity FROM tasks
                     WHERE project_id=$1 AND item=$2",
                )
                .bind(self.p)
                .bind(t.item)
                .fetch_one(&mut **self.tx)
                .await?;
                integrity::inspect(self.tx, self.p, t.item - 1, t.item, &[row]).await?;
            }
            facts.unmet = query_scalar(
                "SELECT COUNT(*) FROM work_dependencies d
                 JOIN tasks t ON d.project_id=t.project_id AND d.target=t.item
                 WHERE d.project_id=$1 AND d.item=$2 AND t.status<>'done'",
            )
            .bind(self.p)
            .bind(t.item)
            .fetch_one(&mut **self.tx)
            .await?;
        }
        if action.checks_children() && !facts.has_unmet() {
            facts.unfinished_children = query_scalar(
                "SELECT COUNT(*) FROM tasks
                 WHERE project_id=$1 AND parent=$2 AND status NOT IN ('done','cancelled')",
            )
            .bind(self.p)
            .bind(t.item)
            .fetch_one(&mut **self.tx)
            .await?;
        }
        Ok(facts)
    }

    async fn check_materials(
        &mut self,
        t: &Task,
        a: &Execute,
        requirements: &mut crate::Requirements,
    ) -> Result<()> {
        // An existing submission or a decision names only the report. Check
        // its original targets now and include them in future replay checks.
        if let Some(report_id) = a.named_report() {
            ensure!(
                t.result.as_ref().and_then(|r| r.report_id.as_ref()) == Some(report_id),
                "invalid_report"
            );
            let raw: String = query_scalar(
                "SELECT data
                 FROM work_reports
                 WHERE project_id=$1 AND item=$2 AND cycle_id=$3 AND report_id=$4",
            )
            .bind(self.p)
            .bind(t.item)
            .bind(&t.cycle_id)
            .bind(report_id)
            .fetch_one(&mut **self.tx)
            .await?;
            ensure!(
                rules::materials_available(&raw, self.access, |key| requirements
                    .need(key, Level::Read))?,
                Denial::ResourceUnavailable.code()
            );
        }
        Ok(())
    }

    pub(super) async fn execute(
        &mut self,
        t: &mut Task,
        a: Execute,
        requirements: &mut crate::Requirements,
    ) -> Result<(&'static str, Value)> {
        let action = Action::from(&a);
        ensure!(action.valid_from(t), Denial::Transition.code());
        let facts = self.graph_facts(t, action).await?;
        let denial = facts
            .reasons(t, action, true)
            .into_iter()
            .min_by_key(Denial::command_priority);
        if let Some(reason) = denial
            && reason != Denial::Report
        {
            bail!(reason.code());
        }
        self.check_materials(t, &a, requirements).await?;
        if let Some(reason) = denial {
            bail!(reason.code());
        }
        self.apply_execution(t, a).await
    }

    async fn start(&mut self, t: &mut Task, reason: Option<String>) -> Result<()> {
        if let Some(s) = &reason {
            text(s)?;
        }
        if t.closed() {
            ensure!(reason.is_some(), "reason_required");
            self.ancestors(t.parent, false).await?;
            t.cycle_id = id();
            self.open_cycle(t, reason.as_deref()).await?;
            t.result = None;
        }
        let review =
            t.resume_stage.as_deref() == Some("review") && t.current_report_in("in_review");
        t.status = if review { "review" } else { "in_progress" }.into();
        t.resume_stage = None;
        if !review && t.assignee_user_id.is_none() {
            t.assignee_user_id = Some(self.actor.into());
        }
        Ok(())
    }

    async fn submit(&mut self, t: &mut Task, report: Submission) -> Result<Value> {
        match report {
            Submission::New {
                result,
                verification,
                materials,
            } => {
                self.report(
                    t,
                    types::Report {
                        result,
                        verification,
                        materials,
                    },
                )
                .await?
            }
            Submission::Existing { .. } => {
                ensure!(t.current_report_in("reported"), "invalid_report")
            }
        }
        t.change_review(Action::Submit)?;
        Ok(json!({"reportId":t.result.as_ref().unwrap().report_id}))
    }

    async fn apply_execution(&mut self, t: &mut Task, a: Execute) -> Result<(&'static str, Value)> {
        use Execute::*;
        let mut details = json!(a);
        let kind = match a {
            Start { reason } => {
                self.start(t, reason).await?;
                "started"
            }
            Report { report } => {
                self.report(t, report).await?;
                details = json!({"reportId":t.result.as_ref().unwrap().report_id});
                "reported"
            }
            Submit { report } => {
                details = self.submit(t, report).await?;
                "submitted"
            }
            Accept { ref report_id, .. } | Rework { ref report_id, .. } => {
                let accept = matches!(a, Accept { .. });
                if let Accept {
                    comment: Some(ref s),
                    ..
                }
                | Rework {
                    feedback: ref s, ..
                } = a
                {
                    text(s)?;
                }
                details["actorId"] = json!(self.actor);
                details["at"] = json!(self.at);
                query(
                    "INSERT INTO work_reviews(project_id,item,report_id,decision)
                     VALUES($1,$2,$3,$4)",
                )
                .bind(self.p)
                .bind(t.item)
                .bind(report_id)
                .bind(details.to_string())
                .execute(&mut **self.tx)
                .await?;
                t.change_review(Action::from(&a))?;
                if accept { "accepted" } else { "rework" }
            }
            Complete { comment } => {
                if let Some(s) = comment {
                    text(&s)?;
                }
                t.complete();
                "completed"
            }
            WithdrawReview { reason } => {
                text(&reason)?;
                t.change_review(Action::WithdrawReview)?;
                "review_withdrawn"
            }
            ReturnToPlan { reason } => {
                text(&reason)?;
                t.status = "planned".into();
                "returned_to_plan"
            }
            Cancel { reason } => {
                text(&reason)?;
                let resolution = json!({"type":"task_cancelled","reason":reason,"actorId":self.actor,"at":self.at});
                query(
                    "UPDATE work_blockers
                     SET resolution=$1
                     WHERE project_id=$2 AND item=$3 AND resolution IS NULL",
                )
                .bind(resolution.to_string())
                .bind(self.p)
                .bind(t.item)
                .execute(&mut **self.tx)
                .await?;
                t.cancel();
                "cancelled"
            }
        };
        if t.closed() {
            let changed = query(
                "UPDATE work_cycles
                 SET ended_us=$1,outcome=$2
                 WHERE project_id=$3 AND item=$4 AND cycle_id=$5 AND ended_us IS NULL",
            )
            .bind(self.at * 1000)
            .bind(&t.status)
            .bind(self.p)
            .bind(t.item)
            .bind(&t.cycle_id)
            .execute(&mut **self.tx)
            .await?;
            ensure!(changed.rows_affected() == 1, "invalid_cycle");
        }
        t.outcome_version += 1;
        Ok((kind, details))
    }
}

pub(crate) async fn attention(tx: &mut Tx<'_>, p: &str, t: &mut Task) -> Result<i64> {
    t.attention.clear();
    if t.closed() {
        return Ok(10);
    }
    let mut rank = 9;
    if t.status == "blocked" {
        use sqlx::Row;
        let row = query(
            "SELECT COUNT(*) AS open_count,
             COUNT(CASE WHEN b.kind='input_required' THEN 1 END) AS questions,
             COUNT(CASE WHEN d.status='cancelled' THEN 1 END) AS cancelled
             FROM work_blockers b LEFT JOIN tasks d ON b.project_id=d.project_id AND b.dependency=d.item
             WHERE b.project_id=$1 AND b.item=$2 AND b.resolution IS NULL",
        )
        .bind(p)
        .bind(t.item)
        .fetch_one(&mut **tx)
        .await?;
        let open: i64 = row.try_get("open_count")?;
        let questions: i64 = row.try_get("questions")?;
        let cancelled: i64 = row.try_get("cancelled")?;
        if questions > 0 {
            rank = 0;
            t.attention
                .push(json!({"type":ATTENTION[0],"count":questions}));
        }
        if cancelled > 0 {
            rank = rank.min(1);
            t.attention
                .push(json!({"type":ATTENTION[1],"count":cancelled}));
        }
        if open == 0 {
            rank = 3;
            t.attention.push(json!({"type":ATTENTION[3]}));
        }
    }
    if t.status == "review" {
        rank = 2;
        t.attention.push(json!({"type":ATTENTION[2]}));
    }
    if t.result
        .as_ref()
        .is_some_and(|r| r.report_current == Some(false))
    {
        rank = rank.min(4);
        t.attention.push(json!({"type":ATTENTION[4]}));
    }
    Ok(rank)
}
