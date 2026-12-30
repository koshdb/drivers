//! Requests and projections are explicit. Keep unselected fields such as
//! pod specs, job parameters and broker arguments out of result history.
use super::*;
use database_domain::{ColumnMeta, GridData, Value};
use serde::{Deserialize, de::DeserializeOwned};

const JSON: &str = "application/json";
#[cfg(feature = "driver-kubernetes")]
const TABLE: &str = "application/json;as=Table;g=meta.k8s.io;v=v1";

fn decode<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    serde_json::from_slice(data)
        .map_err(|_| anyhow!("Unexpected API response. Check the service and version."))
}

fn grid(
    fields: &[(&str, &str)],
    rows: impl Iterator<Item = Vec<Value>>,
    more: bool,
) -> QueryResult {
    let mut grid = GridData::with_capacity(fields.len(), rows.size_hint().0);
    for row in rows {
        grid.push_row(row);
    }
    QueryResult {
        columns: fields
            .iter()
            .map(|&(name, kind)| ColumnMeta::simple(name, kind))
            .collect(),
        grid,
        has_more: more,
        ..QueryResult::empty()
    }
}

#[cfg(any(feature = "driver-jenkins", feature = "driver-rabbitmq"))]
fn text(value: Option<String>) -> Value {
    value.map_or(Value::Null, |s| Value::Text(s.into()))
}

impl ServiceSession {
    fn url(&self, path: &[&str]) -> Url {
        let mut url = self.endpoint.clone();
        url.path_segments_mut()
            .expect("HTTP endpoint")
            .pop_if_empty()
            .extend(path);
        url
    }

    // Check service identity without enumerating queues, jobs or cluster workloads.
    pub(super) async fn probe(&self) -> Result<()> {
        let (url, field) = match self.engine {
            #[cfg(feature = "driver-rabbitmq")]
            EngineKind::RabbitMq => (self.url(&["api", "whoami"]), "name"),
            #[cfg(feature = "driver-jenkins")]
            EngineKind::Jenkins => {
                let mut url = self.url(&["api", "json"]);
                url.query_pairs_mut().append_pair("tree", "mode");
                (url, "mode")
            }
            #[cfg(feature = "driver-kubernetes")]
            EngineKind::Kubernetes => (self.url(&["version"]), "gitVersion"),
            _ => bail!("Unknown service."),
        };
        let mut state = self.state.lock().await;
        let bytes = self.get(&mut state, url, JSON).await?;
        let response = decode::<serde_json::Value>(&bytes)?;
        ensure!(
            response[field].is_string(),
            "The endpoint did not return a {} response.",
            self.engine
        );
        Ok(())
    }

    pub(super) async fn page(
        &self,
        state: &mut State,
        resource: &'static str,
        offset: usize,
        limit: usize,
        _browse: bool,
    ) -> Result<QueryResult> {
        ensure!(
            offset.checked_add(limit + 1).is_some(),
            "Invalid page offset."
        );
        match self.engine {
            #[cfg(feature = "driver-rabbitmq")]
            EngineKind::RabbitMq => self.rabbit_page(state, resource, offset, limit).await,
            #[cfg(feature = "driver-jenkins")]
            EngineKind::Jenkins => self.jenkins_page(state, resource, offset, limit).await,
            #[cfg(feature = "driver-kubernetes")]
            EngineKind::Kubernetes => {
                self.kubernetes_page(state, resource, offset, limit, _browse)
                    .await
            }
            _ => bail!("Unknown service."),
        }
    }

    #[cfg(feature = "driver-rabbitmq")]
    async fn rabbit_page(
        &self,
        state: &mut State,
        resource: &str,
        offset: usize,
        limit: usize,
    ) -> Result<QueryResult> {
        #[derive(Deserialize)]
        struct Page {
            items: Vec<Entry>,
            page: usize,
            page_count: usize,
        }
        #[derive(Deserialize)]
        struct Entry {
            name: String,
            #[serde(rename = "type")]
            kind: Option<String>,
            durable: bool,
            messages: Option<i64>,
            messages_ready: Option<i64>,
            messages_unacknowledged: Option<i64>,
            auto_delete: bool,
            internal: Option<bool>,
        }
        ensure!(
            offset.is_multiple_of(limit),
            "Return to the first page after changing page size."
        );
        let number = offset / limit + 1;
        let queues = resource == "queues";
        let fields = if queues {
            "name,type,durable,auto_delete,messages,messages_ready,messages_unacknowledged"
        } else {
            "name,type,durable,auto_delete,internal"
        };
        let mut url = self.url(&["api", resource, &self.scope]);
        url.query_pairs_mut()
            .append_pair("pagination", "true")
            .append_pair("page", &number.to_string())
            .append_pair("page_size", &limit.to_string())
            .append_pair("columns", fields)
            .append_pair("disable_stats", "true");
        if queues {
            url.query_pairs_mut()
                .append_pair("enable_queue_totals", "true");
        }
        let page: Page = decode(&self.get(state, url, JSON).await?)?;
        let more = page.page < page.page_count;
        ensure!(
            page.page == number
                && page.items.len() <= limit
                && (!more || page.items.len() == limit),
            "Invalid RabbitMQ page. Refresh the first page."
        );
        let mut fields = vec![
            ("name", "TEXT"),
            ("type", "TEXT"),
            ("durable", "BOOL"),
            ("auto delete", "BOOL"),
        ];
        if queues {
            fields.extend([
                ("messages", "INT"),
                ("ready", "INT"),
                ("unacknowledged", "INT"),
            ]);
        } else {
            fields.push(("internal", "BOOL"));
        }
        Ok(grid(
            &fields,
            page.items.into_iter().map(|entry| {
                let mut row = vec![
                    Value::Text(entry.name.into()),
                    text(entry.kind),
                    Value::Bool(entry.durable),
                    Value::Bool(entry.auto_delete),
                ];
                if queues {
                    row.extend(
                        [
                            entry.messages,
                            entry.messages_ready,
                            entry.messages_unacknowledged,
                        ]
                        .map(|n| n.map_or(Value::Null, Value::I64)),
                    );
                } else {
                    row.push(entry.internal.map_or(Value::Null, Value::Bool));
                }
                row
            }),
            more,
        ))
    }

    #[cfg(feature = "driver-jenkins")]
    async fn jenkins_page(
        &self,
        state: &mut State,
        resource: &str,
        offset: usize,
        limit: usize,
    ) -> Result<QueryResult> {
        #[derive(Deserialize)]
        struct Jobs {
            jobs: Vec<Job>,
        }
        #[derive(Deserialize)]
        struct Job {
            name: String,
            color: Option<String>,
            #[serde(rename = "lastBuild")]
            last_build: Option<Build>,
        }
        #[derive(Deserialize)]
        struct Build {
            number: i64,
            result: Option<String>,
        }
        #[derive(Deserialize)]
        struct Queue {
            items: Vec<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            id: i64,
            task: Task,
            blocked: bool,
            stuck: bool,
        }
        #[derive(Deserialize)]
        struct Task {
            name: String,
        }
        let jobs = resource == "jobs";
        let (mut url, projection) = if jobs {
            (
                self.url(&["api", "json"]),
                "jobs[name,color,lastBuild[number,result]]",
            )
        } else {
            (
                self.url(&["queue", "api", "json"]),
                "items[id,task[name],blocked,stuck]",
            )
        };
        // The tree range ends before the last index. Request one extra item
        // so there is no additional count request, including on exact pages.
        let end = offset + limit + 1;
        url.query_pairs_mut()
            .append_pair("tree", &format!("{projection}{{{offset},{end}}}"));
        let response = self.get(state, url, JSON).await?;
        if jobs {
            let Jobs { jobs } = decode(&response)?;
            ensure!(
                jobs.len() <= limit + 1,
                "Jenkins did not honor the requested range."
            );
            let more = jobs.len() > limit;
            Ok(grid(
                &[
                    ("name", "TEXT"),
                    ("color", "TEXT"),
                    ("build", "INT"),
                    ("result", "TEXT"),
                ],
                jobs.into_iter().take(limit).map(|job| {
                    let number = job
                        .last_build
                        .as_ref()
                        .map_or(Value::Null, |b| Value::I64(b.number));
                    vec![
                        Value::Text(job.name.into()),
                        text(job.color),
                        number,
                        text(job.last_build.and_then(|b| b.result)),
                    ]
                }),
                more,
            ))
        } else {
            let Queue { items } = decode(&response)?;
            ensure!(
                items.len() <= limit + 1,
                "Jenkins did not honor the requested range."
            );
            let more = items.len() > limit;
            Ok(grid(
                &[
                    ("id", "INT"),
                    ("task", "TEXT"),
                    ("blocked", "BOOL"),
                    ("stuck", "BOOL"),
                ],
                items.into_iter().take(limit).map(|item| {
                    vec![
                        Value::I64(item.id),
                        Value::Text(item.task.name.into()),
                        Value::Bool(item.blocked),
                        Value::Bool(item.stuck),
                    ]
                }),
                more,
            ))
        }
    }

    #[cfg(feature = "driver-kubernetes")]
    async fn kubernetes_page(
        &self,
        state: &mut State,
        resource: &'static str,
        offset: usize,
        limit: usize,
        browse: bool,
    ) -> Result<QueryResult> {
        #[derive(Deserialize)]
        struct Table {
            kind: String,
            metadata: Metadata,
            #[serde(rename = "columnDefinitions")]
            columns: Vec<Column>,
            rows: Option<Vec<Row>>,
        }
        #[derive(Deserialize)]
        struct Metadata {
            #[serde(rename = "continue", default)]
            next: String,
        }
        #[derive(Deserialize)]
        struct Column {
            name: String,
            #[serde(rename = "type")]
            data_type: String,
        }
        #[derive(Deserialize)]
        struct Row {
            cells: Vec<serde_json::Value>,
        }

        let mut path = match resource {
            "pods" | "services" => vec!["api", "v1"],
            "deployments" | "statefulsets" => vec!["apis", "apps", "v1"],
            "jobs" => vec!["apis", "batch", "v1"],
            _ => bail!("Unsupported Kubernetes resource."),
        };
        path.extend(["namespaces", self.scope.as_str(), resource]);
        let mut url = self.url(&path);
        url.query_pairs_mut()
            .append_pair("includeObject", "None")
            .append_pair("limit", &limit.to_string());
        let token = if offset > 0 {
            let cursor = state
                .cursors
                .iter()
                .find(|c| c.resource == resource && c.offset == offset)
                .context(
                    "Kubernetes requires a continuation token. Go to the first page and use Next.",
                )?;
            url.query_pairs_mut().append_pair("continue", &cursor.token);
            Some(cursor.token.clone())
        } else {
            None
        };
        let table: Table = decode(&self.get(state, url, TABLE).await?)?;
        let rows = table.rows.unwrap_or_default();
        let columns = table.columns;
        ensure!(
            table.kind == "Table"
                && (1..=64).contains(&columns.len())
                && rows.len() <= limit
                && rows.iter().all(|r| r.cells.len() == columns.len()),
            "Invalid Kubernetes table. Refresh the first page."
        );
        let next = table.metadata.next;
        let more = !next.is_empty();
        ensure!(
            !more || (next.len() <= 8192 && !rows.is_empty() && token.as_ref() != Some(&next)),
            "Invalid Kubernetes continuation. Refresh the first page."
        );
        if browse {
            state
                .cursors
                .retain(|c| c.resource != resource || c.offset <= offset);
            if more {
                if state.cursors.len() >= 64 {
                    state.cursors.pop_front();
                }
                state.cursors.push_back(Cursor {
                    resource,
                    offset: offset + rows.len(),
                    token: next,
                });
            }
        }
        let fields: Vec<_> = columns
            .iter()
            .map(|c| (c.name.as_str(), c.data_type.as_str()))
            .collect();
        Ok(grid(
            &fields,
            rows.into_iter().map(|r| {
                r.cells
                    .into_iter()
                    .map(|value| match value {
                        serde_json::Value::String(s) => Value::Text(s.into()),
                        serde_json::Value::Number(n) => n
                            .as_i64()
                            .map_or_else(|| Value::Decimal(n.to_string().into()), Value::I64),
                        serde_json::Value::Bool(b) => Value::Bool(b),
                        _ => Value::Null,
                    })
                    .collect()
            }),
            more,
        ))
    }
}
