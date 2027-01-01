//! Fixed column order and types of the portable standalone format.
//! All identifiers used for export/import come from this manifest.
use crate::Result;
use crate::Tx;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const TABLES: &[(&str, &str, &str)] = &[
    ("core_schema", "singleton,schema_version,host", "iis"),
    ("projects", "project_id,generation", "si"),
    ("local_installation", "singleton,project_id,actor_id", "iss"),
    (
        "project_revisions",
        "project_id,version,actor_id,changed_at_ms,origin,reason,mutation_id,restored_from,changed_fields,snapshot,bindings,knowledge_seq",
        "sisisssisssi",
    ),
    (
        "work_state",
        "project_id,generation,epic_order,next_item",
        "siii",
    ),
    (
        "knowledge",
        "project_id,doc_key,title,body,summary,tags,outline,body_bytes,lines,created_ms,updated_ms,archived,version,record_id,updated_us",
        "sssssssiiiiiisi",
    ),
    (
        "tasks",
        "project_id,item,parent,title,status,archived,position,epic_bucket,epic_position,priority,attention,last_activity,last_seq,updated_at,version,snapshot,search_text,task_id,assignee,updated_us",
        "siissiisiiiiiiissssi",
    ),
    ("work_orders", "project_id,group_id,version", "sii"),
    ("work_dependencies", "project_id,item,target", "sii"),
    (
        "links",
        "project_id,relation_id,item,doc_key,active",
        "ssisi",
    ),
    (
        "work_cycles",
        "project_id,item,cycle_id,actor_id,opened_us,ended_us,reason,outcome",
        "sissiiss",
    ),
    (
        "activity",
        "project_id,item,seq,cycle_id,event,event_id,at_us,task_version,actor_id,report_hash",
        "siisssiiss",
    ),
    (
        "work_reports",
        "project_id,item,report_id,cycle_id,version,data,ordinal,basis_version,basis_snapshot,at_us,knowledge_seq",
        "sissisiisii",
    ),
    ("work_reviews", "project_id,item,report_id,decision", "siss"),
    (
        "work_blockers",
        "project_id,item,blocker_id,cycle_id,seq,dependency,kind,data,resolution",
        "sissiisss",
    ),
    (
        "work_answers",
        "project_id,item,blocker_id,seq,data",
        "sisis",
    ),
    (
        "receipts",
        "project_id,actor_id,mutation_id,request_hash,requirements,result",
        "ssssss",
    ),
    (
        "knowledge_revisions",
        "project_id,doc_key,version,snapshot,kind,text_version,event_id,revision_id,at_us",
        "ssississi",
    ),
    (
        "knowledge_events",
        "project_id,doc_key,seq,version,actor_id,at_ms,action,reason,details,event_id,at_us",
        "ssiisissssi",
    ),
    (
        "knowledge_edges",
        "project_id,parent,child,version,active",
        "sssii",
    ),
    ("knowledge_terms", "project_id,doc_key,term,weight", "sssi"),
    ("work_terms", "project_id,item,term,weight", "sisi"),
];

pub(crate) async fn check(tx: &mut Tx<'_>, pg: bool) -> Result<()> {
    let columns:Vec<(String,String,String)>=sqlx::query_as(if pg {
        "SELECT table_name::text,column_name::text,upper(data_type) FROM information_schema.columns WHERE table_schema='fourdt_core' ORDER BY table_name,ordinal_position"
    } else {
        "SELECT m.name,p.name,upper(p.type) FROM sqlite_schema m JOIN pragma_table_info(m.name) p WHERE m.type='table' ORDER BY m.name,p.cid"
    }).fetch_all(&mut **tx).await?;
    let mut actual = BTreeMap::<String, Vec<(String, String)>>::new();
    for (table, name, kind) in columns {
        actual.entry(table).or_default().push((name, kind));
    }
    for &(name, names, kinds) in TABLES {
        let Some(cols) = actual.get(name) else {
            bail!("invalid_request")
        };
        ensure!(
            cols.len() == kinds.len()
                && cols.iter().map(|c| c.0.as_str()).eq(names.split(','))
                && cols
                    .iter()
                    .zip(kinds.bytes())
                    .all(|(c, k)| c.1 == if k == b'i' { "BIGINT" } else { "TEXT" }),
            "invalid_request"
        );
    }
    let guards: i64 = sqlx::query_scalar(if pg {
        "SELECT count(*) FROM pg_trigger t JOIN pg_class c ON t.tgrelid=c.oid
         JOIN pg_namespace n ON n.oid=c.relnamespace
         WHERE n.nspname='fourdt_core' AND c.relname IN ('tasks','knowledge')
         AND t.tgname=c.relname || '_identity' AND t.tgenabled IN ('O','A')"
    } else {
        "SELECT count(*) FROM sqlite_schema WHERE type='trigger'
         AND tbl_name IN ('tasks','knowledge')
         AND name IN (tbl_name || '_identity', tbl_name || '_uuid')"
    })
    .fetch_one(&mut **tx)
    .await?;
    ensure!(guards == if pg { 2 } else { 4 }, "missing_identity_guard");
    let indexes: BTreeSet<String> = sqlx::query_scalar(if pg {
        "SELECT indexname::text FROM pg_indexes WHERE schemaname='fourdt_core'"
    } else {
        "SELECT name FROM sqlite_schema WHERE type='index'"
    })
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .collect();
    for ddl in include_str!("schema.sql").split(';').map(str::trim) {
        if let Some(def) = ddl
            .strip_prefix("CREATE INDEX ")
            .or_else(|| ddl.strip_prefix("CREATE UNIQUE INDEX "))
        {
            let name = def.split_whitespace().next().unwrap();
            ensure!(indexes.contains(name), "invalid_request");
        }
    }
    Ok(())
}
