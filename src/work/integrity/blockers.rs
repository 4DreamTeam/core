//! Consume each blocker in task order and each answer in question order.
//! Only IDs, counters and resolution digests survive between event pages.
use super::*;

#[derive(Default)]
pub(super) struct History {
    seen: BTreeSet<String>,
    answers: BTreeSet<uuid::Uuid>,
    open: BTreeMap<String, Open>,
    previous: BTreeMap<i64, String>,
}

struct Open {
    kind: String,
    answers: i64,
    resolution: Option<String>,
}

impl History {
    pub(super) fn created(&self) -> i64 {
        self.seen.len() as i64
    }

    pub(super) fn answered(&self) -> i64 {
        self.answers.len() as i64
    }

    pub(super) fn finish(&self) -> Result<()> {
        ensure!(
            self.open.values().all(|b| b.resolution.is_none()),
            "unexpected_blocker_resolution"
        );
        Ok(())
    }

    pub(super) async fn apply(
        &mut self,
        tx: &mut Tx<'_>,
        p: &str,
        t: &Task,
        kind: &str,
        e: &Value,
    ) -> Result<()> {
        let d = &e["details"];
        match kind {
            "started" => ensure!(self.open.is_empty(), "unresolved_blocker"),
            "cancelled" => {
                let resolution = json!({"actorId":e["actorId"],"at":e["at"],
                    "type":"task_cancelled","reason":required(&d["reason"])?});
                let expected = history_digest(resolution)?;
                for b in self.open.values() {
                    ensure!(
                        b.resolution.as_ref() == Some(&expected),
                        "invalid_blocker_resolution"
                    );
                }
                self.open.clear();
            }
            "blocker_created" => self.create(tx, p, t, e).await?,
            "blocker_answered" | "blocker_resolved" => {
                let id = required(&d["blockerId"])?;
                let b = self
                    .open
                    .get_mut(id)
                    .ok_or_else(|| crate::Error::from_code("blocker_not_open"))?;
                let reason = if kind == "blocker_answered" {
                    ensure!(b.kind == "input_required", "invalid_answer");
                    b.answers += 1;
                    let raw: String = query_scalar(
                        "SELECT data FROM work_answers WHERE project_id=$1 AND item=$2 AND blocker_id=$3 AND seq=$4"
                    ).bind(p).bind(t.item).bind(id).bind(b.answers)
                    .fetch_optional(&mut **tx).await?.ok_or_else(|| crate::Error::from_code("missing_answer"))?;
                    let a: Value = serde_json::from_str(&raw)?;
                    // The answer ID belongs to the answer row alone. Its event
                    // identifies it by blocker and ordinal, not by timestamp.
                    let aid = required(&a["answerId"])?;
                    let body = required(&d["body"])?;
                    let resolve = d["resolve"]
                        .as_bool()
                        .ok_or_else(|| crate::Error::from_code("invalid_answer"))?;
                    ensure!(
                        uuid::Uuid::parse_str(aid).is_ok_and(|u| self.answers.insert(u))
                            && d["type"] == "answer"
                            && a == json!({"answerId":aid,"body":body,"resolved":resolve,
                                      "actorId":e["actorId"],"at":e["at"]}),
                        "invalid_answer"
                    );
                    if !resolve {
                        return Ok(());
                    }
                    body
                } else if b.kind == "dependency" {
                    let cause = required(&d["cause"])?;
                    ensure!(
                        matches!(cause, "dependency_done" | "dependency_removed")
                            && *d == json!({"blockerId":id, "cause":cause}),
                        "invalid_dependency_resolution"
                    );
                    cause
                } else {
                    ensure!(
                        d["type"] == "resolve" && d.get("cause").is_none(),
                        "invalid_blocker_resolution"
                    );
                    required(&d["resolution"])?
                };
                let expected = json!({"actorId":e["actorId"],"at":e["at"],"reason":reason});
                ensure!(
                    b.resolution == Some(history_digest(expected)?),
                    "invalid_blocker_resolution"
                );
                self.open.remove(id);
            }
            _ => (),
        }
        Ok(())
    }

    async fn create(&mut self, tx: &mut Tx<'_>, p: &str, t: &Task, e: &Value) -> Result<()> {
        let d = &e["details"];
        let id = required(&d["blockerId"])?;
        ensure!(
            uuid::Uuid::parse_str(id).is_ok() && !self.seen.contains(id),
            "invalid_blocker_id"
        );
        let row = query(
            "SELECT kind,dependency,data,resolution FROM work_blockers
             WHERE project_id=$1 AND item=$2 AND cycle_id=$3 AND blocker_id=$4 AND seq=$5",
        )
        .bind(p)
        .bind(t.item)
        .bind(&t.cycle_id)
        .bind(id)
        .bind(self.created() + 1)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| crate::Error::from_code("missing_blocker"))?;
        let dep: Option<i64> = row.try_get("dependency")?;
        let kind: String = row.try_get("kind")?;
        let (mut data, previous) = if let Some(target) = dep {
            ensure!(
                target > 0 && target != t.item && *d == json!({"blockerId":id,"dependsOn":target}),
                "invalid_dependency_blocker"
            );
            (
                json!({"type":"dependency","dependsOn":target}),
                self.previous.insert(target, id.into()),
            )
        } else {
            ensure!(
                d["type"] == "create" && d.get("dependsOn").is_none(),
                "invalid_blocker"
            );
            let obstacle: Obstacle = serde_json::from_value(d["blocker"].clone())?;
            obstacle.validate()?;
            (
                json!(obstacle),
                serde_json::from_value(d["previousBlockerId"].clone())?,
            )
        };
        if let Some(prior) = &previous {
            ensure!(
                self.seen.contains(prior) && !self.open.contains_key(prior),
                "invalid_previous_blocker"
            );
        }
        data["blockerId"] = json!(id);
        data["previousBlockerId"] = json!(previous);
        for key in ["actorId", "at", "cycleId"] {
            data[key] = e[key].clone();
        }
        let saved: Value = serde_json::from_str(&row.try_get::<String, _>("data")?)?;
        ensure!(data["type"] == kind && saved == data, "invalid_blocker");
        let resolution = row
            .try_get::<Option<String>, _>("resolution")?
            .map(stored_digest)
            .transpose()?;
        self.seen.insert(id.into());
        self.open.insert(
            id.into(),
            Open {
                kind,
                answers: 0,
                resolution,
            },
        );
        Ok(())
    }
}

fn required(value: &Value) -> Result<&str> {
    let s = value
        .as_str()
        .ok_or_else(|| crate::Error::from_code("invalid_blocker_event"))?;
    text(s)?;
    Ok(s)
}
