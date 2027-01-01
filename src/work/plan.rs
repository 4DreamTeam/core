use super::*;

impl Patch {
    pub(crate) fn allowed_when_closed(&self) -> bool {
        self.title.is_none()
            && self.description.is_none()
            && self.expected_outcome.is_none()
            && self.acceptance_criteria.is_none()
            && self.requires_review.is_none()
    }
}

impl Work<'_, '_> {
    pub(super) async fn ancestors(
        &mut self,
        mut parent: Option<i64>,
        allow_closed: bool,
    ) -> Result<()> {
        while let Some(i) = parent {
            let a = self.load(i).await?;
            ensure!(
                !rules::ancestor_closed(&a.status, a.archived(), allow_closed),
                Denial::AncestorClosed.code()
            );
            parent = a.parent;
        }
        Ok(())
    }
    pub(super) async fn order(&mut self, parent: Option<i64>) -> Result<i64> {
        Ok(
            query_scalar("SELECT version FROM work_orders WHERE project_id=$1 AND group_id=$2")
                .bind(self.p)
                .bind(parent.unwrap_or(0))
                .fetch_optional(&mut **self.tx)
                .await?
                .unwrap_or(1),
        )
    }
    async fn bump(&mut self, parent: Option<i64>) -> Result<()> {
        query("INSERT INTO work_orders(project_id,group_id,version) VALUES($1,$2,2) ON CONFLICT(project_id,group_id) DO UPDATE SET version=work_orders.version+1")
 .bind(self.p).bind(parent.unwrap_or(0)).execute(&mut **self.tx).await?;
        Ok(())
    }
    pub(super) async fn epic_version(&mut self) -> Result<i64> {
        Ok(
            query_scalar("SELECT epic_order FROM work_state WHERE project_id=$1")
                .bind(self.p)
                .fetch_one(&mut **self.tx)
                .await?,
        )
    }
    async fn epic_bump(&mut self) -> Result<()> {
        query("UPDATE work_state SET epic_order=epic_order+1 WHERE project_id=$1")
            .bind(self.p)
            .execute(&mut **self.tx)
            .await?;
        Ok(())
    }
    async fn append(&mut self, t: &Task, epic: bool) -> Result<()> {
        if epic {
            query("UPDATE tasks SET epic_bucket=$1,epic_position=(SELECT COALESCE(MAX(epic_position),0)+1 FROM tasks WHERE project_id=$2 AND epic_bucket=$1 AND archived=0) WHERE project_id=$2 AND item=$3")
 .bind(t.bucket()).bind(self.p).bind(t.item).execute(&mut **self.tx).await?;
            self.epic_bump().await
        } else {
            query("UPDATE tasks SET position=(SELECT COALESCE(MAX(position),0)+1 FROM tasks WHERE project_id=$1 AND COALESCE(parent,0)=$2 AND archived=0) WHERE project_id=$1 AND item=$3").bind(self.p).bind(t.parent.unwrap_or(0)).bind(t.item).execute(&mut **self.tx).await?;
            self.bump(t.parent).await
        }
    }
    // Positions are integer ranks, independent of content versions. Only displaced rows move.
    async fn place(&mut self, t: &Task, placement: Placement, epic: bool) -> Result<bool> {
        let old: Vec<(i64, i64)> = if epic {
            query_as("SELECT item,epic_position FROM tasks WHERE project_id=$1 AND archived=0 AND epic_bucket=$2 ORDER BY epic_position,item").bind(self.p).bind(t.bucket()).fetch_all(&mut **self.tx).await?
        } else {
            query_as("SELECT item,position FROM tasks WHERE project_id=$1 AND archived=0 AND COALESCE(parent,0)=$2 ORDER BY position,item").bind(self.p).bind(t.parent.unwrap_or(0)).fetch_all(&mut **self.tx).await?
        };
        let mut list: Vec<_> = old.iter().copied().filter(|x| x.0 != t.item).collect();
        let at = match placement {
            Placement::First => 0,
            Placement::Last => list.len(),
            Placement::Before { item } | Placement::After { item } => {
                list.iter()
                    .position(|r| r.0 == item)
                    .ok_or_else(|| crate::Error::from_code("invalid_anchor"))?
                    + usize::from(matches!(placement, Placement::After { .. }))
            }
        };
        list.insert(at, (t.item, 0));
        if list.iter().map(|x| x.0).eq(old.iter().map(|x| x.0)) {
            return Ok(false);
        }
        for (k, (i, pos)) in list.into_iter().enumerate() {
            let rank = k as i64 + 1;
            if pos == rank {
                continue;
            }
            if epic {
                query("UPDATE tasks SET epic_position=$1,epic_bucket=$2 WHERE project_id=$3 AND item=$4").bind(rank).bind(t.bucket()).bind(self.p).bind(i).execute(&mut **self.tx).await?;
            } else {
                query("UPDATE tasks SET position=$1 WHERE project_id=$2 AND item=$3")
                    .bind(rank)
                    .bind(self.p)
                    .bind(i)
                    .execute(&mut **self.tx)
                    .await?;
            }
        }
        Ok(true)
    }
    pub(super) async fn create(
        &mut self,
        c: Create,
        effects: &mut crate::Effects,
    ) -> Result<WorkChange> {
        self.ancestors(c.parent, false).await?;
        let item = query_scalar(
            "UPDATE work_state SET next_item=next_item+1 WHERE project_id=$1
             AND next_item-1=(SELECT COALESCE(MAX(item),0) FROM tasks WHERE project_id=$1)
             RETURNING next_item-1",
        )
        .bind(self.p)
        .fetch_optional(&mut **self.tx)
        .await?
        .ok_or_else(|| crate::Error::from_code("invalid_numbering"))?;
        let requires_review = match c.requires_review {
            Some(explicit) => explicit,
            None => {
                crate::project::load(self.tx, self.p, None)
                    .await?
                    .require_review_by_default
            }
        };
        let mut t = Task {
            item,
            attention: vec![],
            title: c.title.trim().into(),
            parent: c.parent,
            description: c.description,
            expected_outcome: c.expected_outcome,
            acceptance_criteria: c.acceptance_criteria,
            labels: c.labels,
            priority: c.priority,
            planned_start_date: c.planned_start_date,
            planned_duration_hours: c.planned_duration_hours,
            requires_review,
            is_epic: c.is_epic,
            version: 0,
            basis_version: 1,
            outcome_version: 1,
            status: "planned".into(),
            resume_stage: None,
            cycle_id: id(),
            result: None,
            assignee_user_id: c.assignee_user_id,
            archived_at: None,
            created_at: self.at,
            updated_at: self.at,
        };
        t.validate()?;
        let task_id = uuid::Uuid::new_v4();
        effects.created_task = Some((item, task_id));
        query(
            "INSERT INTO tasks(project_id,item,parent,title,status,archived,position,epic_bucket,
              epic_position,priority,attention,last_activity,version,snapshot,task_id)
             VALUES($1,$2,$3,$4,'planned',0,0,'',0,0,9,$5,1,'{}',$6)",
        )
        .bind(self.p)
        .bind(item)
        .bind(c.parent)
        .bind(&t.title)
        .bind(self.at)
        .bind(task_id.to_string())
        .execute(&mut **self.tx)
        .await?;
        self.open_cycle(&t, None).await?;
        self.append(&t, false).await?;
        if t.is_epic {
            self.append(&t, true).await?;
        }
        let created = json!({"parent":c.parent,"assigneeUserId":t.assignee_user_id,"requiresReview":t.requires_review});
        self.save(&mut t, "created", created).await?;
        if c.parent.is_some() {
            self.propagate(item, []).await?;
        }
        Ok(WorkChange::Create {
            task: t.response(true)?,
            requires_review: t.requires_review,
        })
    }
    pub(super) async fn archive(&mut self, mut t: Task, a: Archive) -> Result<WorkChange> {
        let hide = matches!(a, Archive::Archive);
        if t.archived_at.is_some() == hide {
            return t.response(false).map(WorkChange::ArchiveUnchanged);
        }
        if hide {
            ensure!(t.closed(), "task_not_closed");
            let n: i64 = query_scalar(
                "SELECT COUNT(*) FROM tasks WHERE project_id=$1 AND parent=$2 AND archived=0",
            )
            .bind(self.p)
            .bind(t.item)
            .fetch_one(&mut **self.tx)
            .await?;
            ensure!(n == 0, "archive_children_first");
            self.bump(t.parent).await?;
            if t.is_epic {
                self.epic_bump().await?;
            }
        } else {
            self.ancestors(t.parent, true).await?;
            self.append(&t, false).await?;
            if t.is_epic {
                self.append(&t, true).await?;
            }
        }
        t.archived_at = hide.then_some(self.at);
        self.save(
            &mut t,
            if hide { "archived" } else { "restored" },
            json!({}),
        )
        .await?;
        Ok(WorkChange::Archive {
            task: t.response(true)?,
            archived: hide,
        })
    }
    pub(super) async fn plan(&mut self, mut t: Task, a: Plan) -> Result<TaskChange> {
        let original = t.clone();

        let mut details = json!(a);
        let event = match a {
            Plan::Update { patch: p } => {
                ensure!(!t.closed() || p.allowed_when_closed(), "task_closed");
                if let Some(x) = p.assignee_user_id {
                    t.assignee_user_id = x;
                }
                if let Some(x) = p.title {
                    t.title = x.trim().into();
                }
                if let Some(x) = p.description {
                    t.description = x;
                }
                if let Some(x) = p.expected_outcome {
                    t.expected_outcome = x;
                }
                if let Some(x) = p.acceptance_criteria {
                    t.acceptance_criteria = x;
                }
                if let Some(x) = p.labels {
                    t.labels = x;
                }
                if let Some(x) = p.requires_review {
                    t.requires_review = x;
                }
                if let Some(x) = p.is_epic {
                    t.is_epic = x;
                }
                if let Some(x) = p.priority {
                    t.priority = x;
                }
                if let Some(x) = p.planned_start_date {
                    t.planned_start_date = x;
                }
                if let Some(x) = p.planned_duration_hours {
                    t.planned_duration_hours = x;
                }
                t.validate()?;
                if t == original {
                    return t.response(false);
                }
                let basis = t.title != original.title
                    || t.description != original.description
                    || t.expected_outcome != original.expected_outcome
                    || t.acceptance_criteria != original.acceptance_criteria;
                if basis {
                    t.invalidate();
                }
                if t.bucket() != original.bucket() {
                    self.append(&t, true).await?;
                }
                if t.assignee_user_id != original.assignee_user_id {
                    "assignee_changed"
                } else {
                    "updated"
                }
            }
            Plan::Move {
                parent,
                placement,
                expected_orders,
            } => {
                let groups = BTreeSet::from([parent, t.parent]);
                ensure!(
                    groups.len() == expected_orders.len()
                        && groups == expected_orders.iter().map(|g| g.parent).collect(),
                    "invalid_orders"
                );
                for g in expected_orders {
                    crate::error::expect_version(
                        crate::error::VersionTarget::Order,
                        self.order(g.parent).await?,
                        g.version,
                    )?;
                }
                if parent != t.parent {
                    self.ancestors(t.parent, false).await?;
                    self.ancestors(parent, false).await?;

                    self.bump(t.parent).await?;
                    t.parent = parent;
                }
                if !self.place(&t, placement, false).await? {
                    return t.response(false);
                }
                self.bump(parent).await?;
                "moved"
            }
            Plan::EpicMove {
                planned_start_date,
                placement,
                expected_epic_order_version,
            } => {
                ensure!(t.is_epic, "not_epic");
                crate::error::expect_version(
                    crate::error::VersionTarget::EpicOrder,
                    self.epic_version().await?,
                    expected_epic_order_version,
                )?;
                t.planned_start_date = planned_start_date;
                t.validate()?;
                if !self.place(&t, placement, true).await? && t == original {
                    return t.response(false);
                }
                self.epic_bump().await?;
                "epic_moved"
            }
            Plan::Dependency {
                operation,
                depends_on,
            } => {
                ensure!(t.item != depends_on, "work_cycle");
                let add = matches!(operation, Operation::Add);
                if add {
                    ensure!(!t.closed(), "task_closed");
                    ensure!(
                        self.load(depends_on).await?.archived_at.is_none(),
                        "task_archived"
                    );
                }
                let sql = if add {
                    "INSERT INTO work_dependencies(project_id,item,target) VALUES($1,$2,$3) ON CONFLICT DO NOTHING"
                } else {
                    "DELETE FROM work_dependencies WHERE project_id=$1 AND item=$2 AND target=$3"
                };
                let n = query(sql)
                    .bind(self.p)
                    .bind(t.item)
                    .bind(depends_on)
                    .execute(&mut **self.tx)
                    .await?
                    .rows_affected();
                if n == 0 {
                    return t.response(false);
                }
                if !t.closed() {
                    t.invalidate();
                    self.sync(&mut t).await?;
                }
                "dependency_changed"
            }
        };
        if t.basis_version != original.basis_version {
            details["newBasisVersion"] = json!(t.basis_version);
        }
        self.save(&mut t, event, details).await?;
        if t.outcome_version != original.outcome_version {
            self.propagate(t.item, []).await?;
        } else if original.parent != t.parent {
            // Moving a child changes both groups, but does not change the child's result.
            self.propagate(t.item, [original.parent, t.parent].into_iter().flatten())
                .await?;
        }
        t.response(true)
    }
    // Both kinds of edge point from a prerequisite to the task waiting on it.
    // A topological pass rejects mixed cycles and visits diamond joins only once.
    pub(super) async fn propagate(
        &mut self,
        root: i64,
        extra: impl IntoIterator<Item = i64>,
    ) -> Result<()> {
        let mut affected: BTreeSet<_> = extra.into_iter().collect();
        let moved = !affected.is_empty();
        if !moved {
            let outgoing:Option<i64>=query_scalar("SELECT item FROM tasks WHERE project_id=$1 AND item=$2 AND parent IS NOT NULL UNION ALL SELECT item FROM work_dependencies WHERE project_id=$1 AND target=$2 LIMIT 1")
                .bind(self.p).bind(root).fetch_optional(&mut **self.tx).await?;
            if outgoing.is_none() {
                return Ok(());
            }
        }
        let edges:Vec<(i64,i64)>=query_as("SELECT item,parent FROM tasks WHERE project_id=$1 AND parent IS NOT NULL UNION SELECT target,item FROM work_dependencies WHERE project_id=$1").bind(self.p).fetch_all(&mut **self.tx).await?;
        let graph = crate::graph::Topology::build(edges, affected.iter().copied())
            .ok_or_else(|| crate::Error::from_code("work_cycle"))?;
        let next = graph.next;
        let order = graph.order;
        for i in order {
            if i != root || moved {
                if !affected.contains(&i) {
                    continue;
                }
                let mut t = self.load(i).await?;
                if t.closed() {
                    continue;
                }
                t.invalidate();
                self.sync(&mut t).await?;
                let cause = json!({"sourceItem":root,"newBasisVersion":t.basis_version});
                self.save(&mut t, "basis_changed", cause).await?;
            }
            affected.extend(next.get(&i).into_iter().flatten().copied());
        }
        Ok(())
    }
}
