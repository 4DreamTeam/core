# Reporting a vulnerability

Email [security@4dreamteam.com](mailto:security@4dreamteam.com) privately. Keep sensitive details out of public issues, discussions and pull requests.

Include the Core version or source revision, operating system, build features, database backend, affected operation, expected behavior and observed impact. Provide the smallest steps you can reproduce with synthetic data. Remove secrets and identifying details from any excerpts. Never send credentials, bearer tokens, local Web URLs, client configurations, databases, backups or private project content.

[Standalone](../docs/CLI.md#choose-the-destination-before-writing) runs with local owner access. Connect only trusted clients. Open [SQLite files](../docs/STORAGE.md#local-sqlite) only from trusted sources. A successful integrity check cannot establish trust. Protect project files, [backups](../docs/STORAGE.md#back-up-verify-and-recover) and [Web sessions](../docs/WEB.md#local-session). Use an empty, separate recovery target and verify it before switching clients. [Embedded hosts](../docs/RUST.md#host-policy) are responsible for user authentication and authorization.
