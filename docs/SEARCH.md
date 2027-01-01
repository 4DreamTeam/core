# Search

Use project search when you know the words in a document or task. For task status, schedule, labels, assignment or an exact substring use [Work filters](WORK.md#reads). Both paths respect the actor and project selected by the host.

## Try it

In a fresh private directory with the [CLI](CLI.md#first-session) installed and no external database selection, run the following.

<!-- search -->
```sh
4dt project init --name Search
4dt knowledge create spec --title "Invoice export" --body "Choose columns"
4dt work create --title "Test invoice export"
4dt search invoice --json
4dt search '"invoice export"' --scope knowledge --limit 1 --json
4dt search invocie --scope work --json
4dt work list --query "voice exp" --json
```

The first query has separate Knowledge and Work pages. The phrase selects the document. The misspelling finds the task with `approximate: true`. The last query is a literal substring, which may scan the entire project's task search text.

MCP `project_search` takes one scope, for example `{"scope":"work","query":"invoice","lifecycle":"active","limit":10}`. HTTP uses GET `/search?scope=work&q=invoice&limit=10` under the [project base](HTTP.md#project-and-references). `scope` is `knowledge` or `work`. `lifecycle` is `active` by default, `archived` or `all`. A completed, unarchived task still counts as active here.

## Matching

- The [query parser](../src/search/mod.rs) normalizes Unicode with NFKC, trims, lowercases and collapses whitespace. Supply 1–512 normalized characters without NUL and 1–24 alphanumeric terms of at most 256 bytes each. Use balanced double quotes around nonempty phrases. Invalid input can return `invalid_query`, `invalid_phrase`, `invalid_term` or `invalid_term_count`.
- All terms must match. The index includes English and Russian stems from `rust-stemmers` 2 for words in the corresponding alphabets. Each quoted phrase must also occur as a normalized substring within a single field. Quoting disables spelling corrections.
- If the visible intersection is empty for an unquoted query, a second pass permits one insertion, deletion, substitution or adjacent swap per eligible alphabetic term of 5–48 characters. Look for `approximate` in each hit.

| Indexed text, by weight | Highest first |
| --- | --- |
| [Knowledge](../src/knowledge/mod.rs) | Key (8), title (6), tags (5), summary (3), body (1) |
| [Work](../src/work/mod.rs) | Title (6), labels (5), expected outcome (3), description and criteria (1) |

[Ranking](../src/search/index.rs) uses the best field weight for a term. The matcher adds a small bonus for an exact token and sums term scores. Exact hits precede approximate hits, then higher scores win with ties broken by target identifier as text. Filtering by lifecycle and current visibility happens before pagination. Work events and old document revisions are outside this index. Index updates commit with domain changes. See [diagnostics](STORAGE.md#diagnostics) if derived data is inconsistent.

## Results and pages

Each page has `items` and `nextCursor`. Follow `ref`, `key` or `item` for the full record. A hit includes the current version, title, archive status, task status for Work and an optional fragment. A document may match through a title or tag without a body fragment.

In the [Rust API](RUST.md#typed-search-and-work-lists), match `SearchHit` to select the fragment type. A document fragment contains a one-based body line and text. A task fragment also identifies the field and a zero-based snippet offset within its line. The offset counts Unicode scalar values on the normalized line, starting up to 60 characters before the term. The snippet uses that offset on the trimmed source line and includes up to 200 characters. Normalization can change lengths, so the offset cannot locate the exact term in the original bytes.

Use `limit` 1–50, default 20, even for Work search. Pass the opaque `nextCursor` to `after` with unchanged conditions until there is no next cursor. With both CLI scopes, two independent queries run. Keep the two continuations separate with `--knowledge-after` and `--work-after`. Pass `--after` only for a single scope. A write, actor or visibility change can invalidate a [cursor](../src/pagination.rs). On `invalid_cursor` restart the affected query. See [errors](ERRORS.md) and [search tests](../src/search/tests.rs).
