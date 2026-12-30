# Kosh drivers

Native database and service adapters, data types and the Rust driver SDK for [Kosh](https://github.com/koshdb/kosh). Build one driver here without compiling the desktop or creating a database account.

## Build and verify MySQL

Use stable Rust with edition 2024 support and a native C/C++ toolchain. SQLite and DuckDB compile bundled engine libraries. DuckDB also needs a working C++ compiler and can take substantially longer to build.

```sh
cargo xtask build --only mysql
cargo xtask verify --only mysql
```

For a complete package set, omit `--only` on both commands. For a specific target, add the same `--target` triple to both commands. Cross-compiling also requires the appropriate Rust target, linker and native SDK.

```sh
cargo xtask build --target aarch64-apple-darwin --only postgresql redis
cargo xtask verify --target aarch64-apple-darwin --only postgresql redis
```

After building all twelve packages for the host, run `cargo xtask smoke`. It verifies the entire index before starting any process. DuckDB and libSQL run `SELECT 42` in memory. The other ten packages must reject commands before login. Each process has a 30-second timeout. Run this test only on packages built from trusted source.

Each build writes the selected executables and replaces the target's index in `dist/drivers/`. Use the same driver order when verifying a subset. An older executable left in the directory is outside that subset. Use a clean checkout for distribution.

| Package family | Engines | Cargo features |
| --- | --- | --- |
| Built into the standard desktop | SQLite | `driver-sqlite` |
| `mysql` | MySQL and MariaDB | `driver-mysql` |
| `postgresql` | PostgreSQL | `driver-postgres` |
| `libsql` | libSQL and Turso | `driver-libsql,driver-sqlite` |
| `duckdb` | DuckDB | `driver-duckdb` |
| `mongodb` | MongoDB | `driver-mongodb` |
| `redis` | Redis and Valkey | `driver-redis` |
| `clickhouse` | ClickHouse | `driver-clickhouse` |
| `s3` | [Amazon S3](https://github.com/koshdb/driver-s3) (read only) | `driver-s3` |
| `sqlserver` | SQL Server | `driver-mssql` |
| `rabbitmq` | RabbitMQ Management (read only) | `driver-rabbitmq` |
| `jenkins` | Jenkins (read only) | `driver-jenkins` |
| `kubernetes` | Kubernetes (read only) | `driver-kubernetes` |

The file `kosh-drivers-<version>-<target>.json` maps each family to the SHA-256 digest, byte count and filename of its executable. Verification regenerates this index using local package files. It checks consistency only. Anyone replacing both a file and its index can produce matching checksums. The desktop embeds the approved index at build time, so distribute the same bytes it pins. Native drivers run under the current user and receive the selected database profile. The launcher passes an allowlist of system paths, temporary directories, locale, timezone and certificate settings. Shell secrets and loader overrides are excluded. This reduces accidental disclosure. Native code still has the user's file and network access.

## Browse service resources

Install the service package, enter the host without a scheme, then choose a resource in the explorer. Each service also supports `LIST <resource>` in the console.

| Service | HTTPS port | Scope in `profile.database` | Authentication | Resources |
| --- | --- | --- | --- | --- |
| [RabbitMQ management API](https://www.rabbitmq.com/docs/http-api-reference) | 15671 | Virtual host, default `/` | Username and password | `queues`, `exchanges` |
| [Jenkins remote API](https://www.jenkins.io/doc/book/using/remote-access-api/) | 443 | Context path such as `/jenkins`, or empty for the server root | Username and API token | `jobs`, `queue` |
| [Kubernetes API](https://kubernetes.io/docs/reference/using-api/api-concepts/) | 6443 | One namespace, default `default` | Bearer token, empty username | `pods`, `services`, `deployments`, `statefulsets`, `jobs` |

Use the password field for passwords and tokens. Leave credentials empty only when the endpoint allows anonymous reads. Use a trusted server certificate and the final host. The drivers reject redirects and allow plain HTTP only when TLS is explicitly disabled on loopback.

The connection check verifies service identity. Opening a resource checks permissions and requests one page, up to 500 rows or 2 MiB. Reduce the page size if a response is too large. Kubernetes requires Table responses. Use Next for subsequent pages and refresh from page one if a continuation expires. Jenkins lists top-level jobs and queued tasks. The drivers support no writes, arbitrary HTTP calls, SQL filters or background polling.

Each profile serializes requests across tabs, reuses one HTTP client and drops it after the idle period. Browsing resumes on demand without a second login probe.

## Idle connections

The manager admits one profile per configured host and port. Legacy `options.server_connection_limit` values cannot increase the limit. A reservation lasts through login, idle release and disconnect. MongoDB uses one profile with one application socket and polling monitoring per member. The limit applies within one manager. It cannot identify DNS aliases, additional replica members or independent processes, or control HTTP pools and third-party transports.

`ConnectionManager::server_usage` returns used and available capacity as (reserved profiles, limit). `DatabaseSession::activity` inspects driver state on demand without running a query. A released socket leaves its slot reserved so the same profile can resume.

MySQL, MariaDB, PostgreSQL, Redis and Valkey share one session across tabs for a saved profile. After two minutes without activity, the driver releases the socket used to browse the catalog, unfiltered tables or Redis and Valkey key previews. The next request opens one connection and restores the selected database or schema. No keepalive query is needed.

Set `options.browser_idle_secs` in the connection profile to a string containing the idle period in seconds. Use `"0"` to keep the socket open. The default is `"120"`, with a maximum of one day.

Custom SQL, SQL filters, batches and Redis or Valkey console commands keep the session open until you disconnect. This preserves temporary tables, transactions and command state. Redis and Valkey key patterns use `SCAN MATCH` and remain eligible for idle release. Server timeouts still apply.

## Query previews

A plain table read such as `SELECT * FROM orders` requests at most one row beyond the preview size on MySQL, MariaDB, PostgreSQL and remote libSQL. The extra row tells the grid whether more results exist. The driver preserves explicit limits and leaves complex statements to the caller. Use an explicit limit on filtered or joined queries when transfer size matters.

ClickHouse uses its HTTP limit setting. DuckDB bounds the result inside the query and starts with one execution thread. A user can adjust parallelism with `SET threads`. Result limits do not bound the cost of a sort, join or aggregation.

## Local SQLite processes

The standard desktop opens ordinary local SQLite files in process. Every profile has its own handle, transaction state and temporary tables. Local libSQL files use the optional libSQL package. Credentials, URIs and custom options require a dedicated driver process. Kosh never replays writes after a driver failure.

Use a dedicated process for crash isolation, `ATTACH` and process-wide settings such as heap limits. Set `options.sqlite_isolated` to `"true"` for that profile. Staging, production, URI connections and community packages always use dedicated processes. The shared pipe is private to the packaged worker. Driver authors can keep using the single-session SDK protocol.

## Project boundaries

- [database-domain](crates/database-domain) owns shared schema, result and mutation types.
- [driver-plugin-sdk](crates/driver-plugin-sdk) owns the Rust trait and the newline-delimited request and response protocol.
- [database-drivers](crates/database-drivers) owns adapters, connection reuse, the session manager and the driver executable.
- [xtask](xtask) builds packages and checks their integrity. Only a manual run of [Driver checks](.github/workflows/check.yml) produces multi-platform CI artifacts. This workflow never publishes a release.

The shared crates started at [desktop commit 314ed65](https://github.com/koshdb/kosh/commit/314ed65e302edcd2cb747e8ddf4d416f02c8c66a). Maintain them here and update the desktop's pinned snapshot in a separate reviewed change. Keep driver versions aligned with the consuming build. Community registration belongs in the [registry](https://github.com/koshdb/registry). Registration alone does not grant permission to execute a package.

## Contribute

See the [development and testing guide](CONTRIBUTING.md) and the [in-memory driver example](crates/driver-plugin-sdk/examples/community_driver.rs). The project uses the [Apache 2.0 license](LICENSE).
