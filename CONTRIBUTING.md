# Developing a driver

For an independent adapter, start from the [example](crates/driver-plugin-sdk/examples/community_driver.rs). Pin `driver-plugin-sdk` and `database-domain` to the same reviewed commit. Implement `ExternalDriver` and start the process with `serve_stdio`. Keep stdout dedicated to the protocol. Omit credentials, database contents and full SQL text from logs.

Run a sample request without any database service.

```sh
printf '%s\n' '{"id":1,"method":"Ping"}' '{"id":2,"method":"Disconnect"}' | cargo run --locked --quiet -p driver-plugin-sdk --example community_driver
```

The sample returns fixed data. For a real driver, enforce connection state, page limits and read-only behavior. Release server resources on disconnect. Ensure each response carries its request ID and fits within the 16 MiB frame limit. If the engine supports atomic batches, override the SDK's sequential batch fallback and test rollback on a failing statement. An interruption after dispatch can leave write status unknown. Never silently retry such a write.

## Run checks

The regular test job exercises SQLite, libSQL and the pure Rust network adapters. Subprocess tests cover catalog inspection, filtered reads, rollback and oversized values.

```sh
cargo fmt -p xtask --check
cargo clippy --locked --workspace --all-targets --no-default-features --features database-drivers/driver-sqlite,database-drivers/driver-libsql,database-drivers/pure-rust -- -D warnings
cargo test --locked --workspace --no-default-features --features database-drivers/driver-sqlite,database-drivers/driver-libsql,database-drivers/pure-rust
```

Run the service tests independently with temporary loopback listeners. These tests exercise the packaged worker protocol, page bounds, socket reuse, idle release, cancellation and safe errors. They use synthetic HTTP responses without contacting any real deployment.

```sh
cargo test --locked -p database-drivers --no-default-features --features driver-rabbitmq,driver-jenkins,driver-kubernetes --test service_drivers
```

Run `cargo test --locked --workspace` for all built-in adapters, including bundled DuckDB. Tests marked ignored require disposable services. Only run them with isolated loopback fixtures as described below.

| Service | Port | Fixture |
| --- | --- | --- |
| MySQL | 33789 | User `root`, database `kosh`, table `sample(id INT)` containing 1 and 2 |
| PostgreSQL | 54789 | User `kosh`, database `postgres`, table `sample(id INT)` containing 1 and 2 |
| Redis | 63789 | An 8 KiB ASCII string at `preview:large` and a three-member set at `preview:items` |

```sh
cargo test --locked -p database-drivers --no-default-features --features driver-mysql,driver-postgres,driver-redis -- --ignored
```

## Submit a change

- For a community driver, keep your source and build process in your own repository. Follow the [registration guide](https://github.com/koshdb/registry) to submit metadata.
- For an official adapter, include tests for failed connection cleanup, pagination and interruption. State which engine versions and targets were exercised. Include an SDK compatibility note if the wire format changes.
- For a desktop update, verify the selected package bytes and the target index together. The desktop's `KOSH_DRIVER_DIR` should point to the absolute path of `dist/drivers` when building against these packages. The desktop team controls release approval and distribution.
