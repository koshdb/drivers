# Kosh drivers

Native database adapters, data types and the Rust driver SDK for [Kosh](https://github.com/koshdb/kosh). Build one driver here without compiling the desktop or creating a database account.

## Build and verify SQLite

Use stable Rust with edition 2024 support and a native C/C++ toolchain. SQLite and DuckDB compile bundled engine libraries. DuckDB also needs a working C++ compiler and can take substantially longer to build.

```sh
cargo xtask build --only sqlite
cargo xtask verify --only sqlite
```

For a complete package set, omit `--only` on both commands. For a specific target, add the same `--target` triple to both commands. Cross-compiling also requires the appropriate Rust target, linker and native SDK.

```sh
cargo xtask build --target aarch64-apple-darwin --only postgresql redis
cargo xtask verify --target aarch64-apple-darwin --only postgresql redis
```

After building all nine packages for the host, run `cargo xtask smoke`. It verifies the entire index before starting any process. SQLite, DuckDB and libSQL run `SELECT 42` in memory. The other six packages must reject commands before login. Each process has a 30-second timeout. Run this test only on packages built from trusted source.

Each build writes the selected executables and replaces the target's index in `dist/drivers/`. Use the same driver order when verifying a subset. An older executable left in the directory is outside that subset. Use a clean checkout for distribution.

| Package family | Engines | Cargo features |
| --- | --- | --- |
| Built into the standard desktop | MySQL and MariaDB | `driver-mysql` |
| `sqlite` | SQLite | `driver-sqlite` |
| `postgresql` | PostgreSQL | `driver-postgres` |
| `libsql` | libSQL and Turso | `driver-libsql,driver-sqlite` |
| `duckdb` | DuckDB | `driver-duckdb` |
| `mongodb` | MongoDB | `driver-mongodb` |
| `redis` | Redis and Valkey | `driver-redis` |
| `clickhouse` | ClickHouse | `driver-clickhouse` |
| `s3` | [Amazon S3](https://github.com/koshdb/driver-s3) (read only) | `driver-s3` |
| `sqlserver` | SQL Server | `driver-mssql` |

The file `kosh-drivers-<version>-<target>.json` maps each family to the SHA-256 digest, byte count and filename of its executable. Verification regenerates this index using local package files. It checks consistency only. Anyone replacing both a file and its index can produce matching checksums. The desktop embeds the approved index at build time, so distribute the same bytes it pins. Native drivers run under the current user and receive the selected database profile. The launcher passes an allowlist of system paths, temporary directories, locale, timezone and certificate settings. Shell secrets and loader overrides are excluded. This reduces accidental disclosure. Native code still has the user's file and network access.

## Idle connections

The manager admits at most two profiles per configured host and port. Set `options.server_connection_limit` to `"1"` for a stricter profile. The lowest limit among the requested and reserved profiles applies. A reservation lasts through login, idle release and disconnect. MongoDB uses one profile with one application socket and polling monitoring per member. The limit applies within one manager. It cannot identify DNS aliases, additional replica members or independent processes, or control HTTP pools and third-party transports.

`ConnectionManager::server_usage` returns used and available capacity as (reserved profiles, limit). `DatabaseSession::activity` inspects driver state on demand without running a query. A released socket leaves its slot reserved so the same profile can resume.

MySQL, MariaDB, PostgreSQL, Redis and Valkey share one session across tabs for a saved profile. After two minutes without activity, the driver releases the socket used to browse the catalog, unfiltered tables or Redis and Valkey key previews. The next request opens one connection and restores the selected database or schema. No keepalive query is needed.

Set `options.browser_idle_secs` in the connection profile to a string containing the idle period in seconds. Use `"0"` to keep the socket open. The default is `"120"`, with a maximum of one day.

Custom SQL, SQL filters, batches and Redis or Valkey console commands keep the session open until you disconnect. This preserves temporary tables, transactions and command state. Redis and Valkey key patterns use `SCAN MATCH` and remain eligible for idle release. Server timeouts still apply.

## Query previews

A plain table read such as `SELECT * FROM orders` requests at most one row beyond the preview size on MySQL, MariaDB, PostgreSQL and remote libSQL. The extra row tells the grid whether more results exist. The driver preserves explicit limits and leaves complex statements to the caller. Use an explicit limit on filtered or joined queries when transfer size matters.

ClickHouse uses its HTTP limit setting. DuckDB bounds the result inside the query and starts with one execution thread. A user can adjust parallelism with `SET threads`. Result limits do not bound the cost of a sort, join or aggregation.

## Local SQLite processes

One verified SQLite executable hosts up to four local or development profiles. This includes local libSQL files without a URI, credentials or custom options. Shared handles each start with a 512 KiB page cache. Each has its own database handle, temporary tables and transaction state. A cancelled request retires only its channel. An unexpected process exit disconnects the group and requires an explicit reconnect. Kosh never replays a write.

Use a dedicated process for crash isolation, `ATTACH` and process-wide settings such as heap limits. Set `options.sqlite_isolated` to `"true"` for that profile. Staging, production, URI connections and community packages always use dedicated processes. The shared pipe is private to the packaged worker. Driver authors can keep using the single-session SDK protocol.

## Project boundaries

- [database-domain](crates/database-domain) owns shared schema, result and mutation types.
- [driver-plugin-sdk](crates/driver-plugin-sdk) owns the Rust trait and the newline-delimited request and response protocol.
- [database-drivers](crates/database-drivers) owns adapters, connection reuse, the session manager and the driver executable.
- [xtask](xtask) builds packages and checks their integrity. Only a manual run of [Driver checks](.github/workflows/check.yml) produces multi-platform CI artifacts. This workflow never publishes a release.

The shared crates started at [desktop commit 314ed65](https://github.com/koshdb/kosh/commit/314ed65e302edcd2cb747e8ddf4d416f02c8c66a). Maintain them here and update the desktop's pinned snapshot in a separate reviewed change. Keep driver versions aligned with the consuming build. Community registration belongs in the [registry](https://github.com/koshdb/registry). Registration alone does not grant permission to execute a package.

## Contribute

See the [development and testing guide](CONTRIBUTING.md) and the [in-memory driver example](crates/driver-plugin-sdk/examples/community_driver.rs). The project uses the [Apache 2.0 license](LICENSE).
