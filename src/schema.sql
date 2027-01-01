CREATE TABLE core_schema (
    singleton BIGINT PRIMARY KEY CHECK (singleton = 1),
    schema_version BIGINT NOT NULL,
    host TEXT NOT NULL CHECK (host IN ('standalone', 'embedded'))
);
CREATE TABLE projects (
    project_id TEXT PRIMARY KEY NOT NULL,
    generation BIGINT NOT NULL DEFAULT 0
);
CREATE TABLE local_installation (
    singleton BIGINT PRIMARY KEY CHECK (singleton = 1),
    project_id TEXT NOT NULL REFERENCES projects(project_id),
    actor_id TEXT NOT NULL
);
CREATE TABLE project_revisions (
    project_id TEXT NOT NULL REFERENCES projects(project_id),
    version BIGINT NOT NULL CHECK (version > 0),
    actor_id TEXT NOT NULL,
    changed_at_ms BIGINT NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('init','update','restore','archive')),
    reason TEXT NOT NULL,
    mutation_id TEXT,
    restored_from BIGINT,
    changed_fields TEXT NOT NULL,
    snapshot TEXT NOT NULL,
    bindings TEXT NOT NULL,
    knowledge_seq BIGINT NOT NULL CHECK(knowledge_seq>=0),
    UNIQUE(project_id,actor_id,mutation_id),
    PRIMARY KEY(project_id, version)
);
CREATE TABLE work_state (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES projects(project_id),
    generation BIGINT NOT NULL DEFAULT 0,
    epic_order BIGINT NOT NULL DEFAULT 1,
    next_item BIGINT NOT NULL CHECK (next_item > 0)
);
CREATE TABLE knowledge (
    project_id TEXT NOT NULL REFERENCES projects(project_id),
    doc_key TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    summary TEXT NOT NULL,
    tags TEXT NOT NULL,
    outline TEXT NOT NULL,
    body_bytes BIGINT NOT NULL,
    lines BIGINT NOT NULL,
    created_ms BIGINT NOT NULL,
    updated_ms BIGINT NOT NULL,
    archived BIGINT NOT NULL CHECK(archived IN (0,1)),
    version BIGINT NOT NULL CHECK (version > 0),
    record_id TEXT NOT NULL,
    updated_us BIGINT NOT NULL,
    UNIQUE(project_id, record_id),
    PRIMARY KEY(project_id, doc_key)
);
CREATE TABLE tasks (
    project_id TEXT NOT NULL REFERENCES projects(project_id),
    item BIGINT NOT NULL CHECK(item>0),
    parent BIGINT,
    title TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('planned','in_progress','blocked','review','done','cancelled')),
    archived BIGINT NOT NULL CHECK(archived IN (0,1)),
    position BIGINT NOT NULL,
    epic_bucket TEXT NOT NULL,
    epic_position BIGINT NOT NULL,
    priority BIGINT NOT NULL,
    attention BIGINT NOT NULL,
    last_activity BIGINT NOT NULL, last_seq BIGINT NOT NULL DEFAULT 0,
    updated_at BIGINT NOT NULL DEFAULT 0,
    version BIGINT NOT NULL CHECK(version>0),
    snapshot TEXT NOT NULL,
    search_text TEXT NOT NULL DEFAULT '',
    task_id TEXT NOT NULL,
    assignee TEXT,
    updated_us BIGINT NOT NULL DEFAULT 0,
    UNIQUE(project_id, task_id),
    PRIMARY KEY(project_id,item),
    FOREIGN KEY(project_id,parent) REFERENCES tasks(project_id,item) DEFERRABLE INITIALLY DEFERRED,
    CHECK(parent <> item)
);
CREATE INDEX task_siblings ON tasks(project_id,parent,archived,position);
CREATE INDEX task_children ON tasks(project_id,parent,status) WHERE parent IS NOT NULL;
CREATE INDEX task_positions ON tasks(project_id,(COALESCE(parent,0)),archived,position,item);
CREATE INDEX task_epics ON tasks(project_id,epic_bucket,archived,epic_position);
CREATE INDEX task_status ON tasks(project_id,archived,status,updated_at DESC,item DESC);
CREATE INDEX task_priority ON tasks(project_id,archived,priority DESC,item DESC);
CREATE INDEX task_assignee ON tasks(project_id,archived,assignee,updated_us DESC,item DESC);
CREATE INDEX task_updated ON tasks(project_id,archived,updated_us DESC,item DESC);
CREATE INDEX task_resume ON tasks(project_id,archived,attention,priority DESC,last_activity DESC,item DESC);
CREATE TABLE work_orders (
    project_id TEXT NOT NULL REFERENCES projects(project_id),
    group_id BIGINT NOT NULL, version BIGINT NOT NULL,
    PRIMARY KEY(project_id,group_id)
);
CREATE TABLE work_dependencies (
    project_id TEXT NOT NULL, item BIGINT NOT NULL, target BIGINT NOT NULL,
    PRIMARY KEY(project_id,item,target), CHECK(item<>target),
    FOREIGN KEY(project_id,item) REFERENCES tasks(project_id,item),
    FOREIGN KEY(project_id,target) REFERENCES tasks(project_id,item)
);
CREATE INDEX work_dependents ON work_dependencies(project_id,target,item);
CREATE TABLE links (
    project_id TEXT NOT NULL, relation_id TEXT NOT NULL, item BIGINT NOT NULL, doc_key TEXT NOT NULL,
    active BIGINT NOT NULL CHECK(active IN (0,1)),
    PRIMARY KEY(project_id,relation_id),
    FOREIGN KEY(project_id,item) REFERENCES tasks(project_id,item),
    FOREIGN KEY(project_id,doc_key) REFERENCES knowledge(project_id,doc_key)
);
CREATE UNIQUE INDEX active_references ON links(project_id,item,doc_key) WHERE active=1;
CREATE INDEX knowledge_references ON links(project_id,doc_key,active,item);
CREATE TABLE work_cycles (
    project_id TEXT NOT NULL, item BIGINT NOT NULL, cycle_id TEXT NOT NULL,
    actor_id TEXT NOT NULL, opened_us BIGINT NOT NULL, ended_us BIGINT, reason TEXT, outcome TEXT,
    PRIMARY KEY(project_id,item,cycle_id), UNIQUE(project_id,cycle_id),
    FOREIGN KEY(project_id,item) REFERENCES tasks(project_id,item),
    CHECK(ended_us IS NULL OR ended_us>=opened_us)
);
CREATE UNIQUE INDEX current_cycle ON work_cycles(project_id,item) WHERE ended_us IS NULL;
CREATE TABLE activity (
    project_id TEXT NOT NULL, item BIGINT NOT NULL, seq BIGINT NOT NULL,
    cycle_id TEXT NOT NULL, event TEXT NOT NULL,
    event_id TEXT NOT NULL, at_us BIGINT NOT NULL, task_version BIGINT NOT NULL CHECK(task_version>0),
    actor_id TEXT NOT NULL, report_hash TEXT,
    UNIQUE(project_id,event_id),
    CHECK(seq>0),
    FOREIGN KEY(project_id,item,cycle_id) REFERENCES work_cycles(project_id,item,cycle_id),
    PRIMARY KEY(project_id,item,seq),
    FOREIGN KEY(project_id,item) REFERENCES tasks(project_id,item)
);
CREATE INDEX work_cycle_history ON activity(project_id,item,cycle_id,seq);
CREATE TABLE work_reports (
    project_id TEXT NOT NULL, item BIGINT NOT NULL, report_id TEXT NOT NULL,
    cycle_id TEXT NOT NULL, version BIGINT NOT NULL CHECK(version>0), data TEXT NOT NULL,
    ordinal BIGINT NOT NULL CHECK (ordinal>0), basis_version BIGINT NOT NULL, basis_snapshot TEXT NOT NULL,
    at_us BIGINT NOT NULL, knowledge_seq BIGINT NOT NULL CHECK(knowledge_seq>=0),
    UNIQUE(project_id,item,version),
    PRIMARY KEY(project_id,item,report_id), UNIQUE(project_id,item,ordinal), UNIQUE(project_id,report_id),
    FOREIGN KEY(project_id,item,cycle_id) REFERENCES work_cycles(project_id,item,cycle_id),
    FOREIGN KEY(project_id,item) REFERENCES tasks(project_id,item)
);
CREATE TABLE work_reviews (
    project_id TEXT NOT NULL, item BIGINT NOT NULL, report_id TEXT NOT NULL,
    decision TEXT NOT NULL,
    PRIMARY KEY(project_id,item,report_id),
    FOREIGN KEY(project_id,item,report_id) REFERENCES work_reports(project_id,item,report_id)
);
CREATE TABLE work_blockers (
    project_id TEXT NOT NULL, item BIGINT NOT NULL, blocker_id TEXT NOT NULL,
    cycle_id TEXT NOT NULL, seq BIGINT NOT NULL, dependency BIGINT,
    kind TEXT NOT NULL, data TEXT NOT NULL, resolution TEXT,
    FOREIGN KEY(project_id,item,cycle_id) REFERENCES work_cycles(project_id,item,cycle_id),
    PRIMARY KEY(project_id,item,blocker_id), UNIQUE(project_id,item,seq),
    FOREIGN KEY(project_id,item) REFERENCES tasks(project_id,item),
    FOREIGN KEY(project_id,dependency) REFERENCES tasks(project_id,item)
);
CREATE UNIQUE INDEX open_dependency ON work_blockers(project_id,item,dependency) WHERE resolution IS NULL;
CREATE TABLE work_answers (
    project_id TEXT NOT NULL, item BIGINT NOT NULL, blocker_id TEXT NOT NULL,
    seq BIGINT NOT NULL, data TEXT NOT NULL,
    PRIMARY KEY(project_id,item,blocker_id,seq),
    FOREIGN KEY(project_id,item,blocker_id) REFERENCES work_blockers(project_id,item,blocker_id)
);
CREATE TABLE receipts (
    project_id TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    mutation_id TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    requirements TEXT NOT NULL,
    result TEXT NOT NULL,
    PRIMARY KEY(project_id, actor_id, mutation_id),
    FOREIGN KEY(project_id) REFERENCES projects(project_id)
);

CREATE INDEX knowledge_recent ON knowledge(project_id,archived,updated_us DESC,doc_key);
CREATE INDEX knowledge_catalog ON knowledge(project_id,archived,doc_key);
CREATE TABLE knowledge_revisions (
    project_id TEXT NOT NULL, doc_key TEXT NOT NULL, version BIGINT NOT NULL,
    snapshot TEXT NOT NULL, kind TEXT NOT NULL, text_version BIGINT NOT NULL,
    event_id TEXT NOT NULL, revision_id TEXT, at_us BIGINT NOT NULL,
    PRIMARY KEY(project_id,doc_key,version), UNIQUE(project_id,revision_id), UNIQUE(project_id,event_id),
    CHECK ((kind IN ('archived','restored') AND revision_id IS NULL AND text_version<version)
        OR (kind IN ('created','updated','revision_restored') AND revision_id IS NOT NULL AND text_version=version)),
    FOREIGN KEY(project_id,doc_key,text_version) REFERENCES knowledge_revisions(project_id,doc_key,version) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(project_id,doc_key) REFERENCES knowledge(project_id,doc_key)
);
CREATE TABLE knowledge_events (
    project_id TEXT NOT NULL, doc_key TEXT NOT NULL, seq BIGINT NOT NULL,
    version BIGINT NOT NULL, actor_id TEXT NOT NULL, at_ms BIGINT NOT NULL,
    action TEXT NOT NULL, reason TEXT NOT NULL, details TEXT NOT NULL,
    event_id TEXT NOT NULL, at_us BIGINT NOT NULL, UNIQUE(project_id,event_id),
    PRIMARY KEY(project_id,doc_key,seq), UNIQUE(project_id,seq), CHECK(seq>0),
    FOREIGN KEY(project_id,doc_key) REFERENCES knowledge(project_id,doc_key)
);
CREATE TABLE knowledge_edges (
    project_id TEXT NOT NULL, parent TEXT NOT NULL, child TEXT NOT NULL,
    version BIGINT NOT NULL CHECK(version>0), active BIGINT NOT NULL CHECK(active IN (0,1)),
    PRIMARY KEY(project_id,parent,child), CHECK(parent<>child),
    FOREIGN KEY(project_id,parent) REFERENCES knowledge(project_id,doc_key),
    FOREIGN KEY(project_id,child) REFERENCES knowledge(project_id,doc_key)
);
CREATE INDEX knowledge_parents ON knowledge_edges(project_id,child,active);
CREATE TABLE knowledge_terms (
    project_id TEXT NOT NULL, doc_key TEXT NOT NULL, term TEXT NOT NULL,
    weight BIGINT NOT NULL,
    PRIMARY KEY(project_id,doc_key,term),
    FOREIGN KEY(project_id,doc_key) REFERENCES knowledge(project_id,doc_key)
);
CREATE INDEX knowledge_lookup ON knowledge_terms(project_id,term,doc_key);
CREATE TABLE work_terms (
    project_id TEXT NOT NULL, item BIGINT NOT NULL, term TEXT NOT NULL,
    weight BIGINT NOT NULL,
    PRIMARY KEY(project_id,item,term),
    FOREIGN KEY(project_id,item) REFERENCES tasks(project_id,item)
);
CREATE INDEX work_lookup ON work_terms(project_id,term,item);
