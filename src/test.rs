#[cfg(test)]
mod constant {
    use crate::constant;

    #[test]
    fn test_addr() {
        let addr = if cfg!(debug_assertions) {
            "127.0.0.1"
        } else {
            "0.0.0.0"
        };

        assert_eq!(addr, constant::ADDR)
    }
}

#[cfg(test)]
mod database {
    use serde_json::json;
    use std::{
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };
    use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};

    use crate::{
        database::{LogDatabase, RecordFilter},
        model::{
            log::{Level, Log, Record, StoredRecord},
            stats::Bucket,
        },
    };

    /// 创建唯一的临时数据库路径。
    fn temp_database_path(prefix: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系统时间应晚于 UNIX_EPOCH")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("{prefix}-{}-{unique}.duckdb", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// 构造一条可选字段全为空的日志。
    fn sample_log(app: &str) -> Log {
        Log {
            source: None,
            host: None,
            app: app.to_owned(),
            pid: None,
            level: None,
            msg: "test message".to_owned(),
            fields: None,
            time: None,
        }
    }

    /// 构造一个 UTC 时间，供入库测试使用。
    fn utc_datetime(
        year: i32,
        month: Month,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
    ) -> OffsetDateTime {
        PrimitiveDateTime::new(
            Date::from_calendar_date(year, month, day).expect("日期应合法"),
            Time::from_hms(hour, minute, second).expect("时间应合法"),
        )
        .assume_utc()
    }

    /// 写入一条日志，返回自增 ID。
    fn insert_log(
        database: &LogDatabase,
        log: Log,
        remote_ip: &str,
        ingest_time: OffsetDateTime,
    ) -> i64 {
        database
            .insert_record(&Record::new(log, ingest_time, remote_ip.to_owned()))
            .expect("应能写入测试日志")
    }

    fn query(database: &LogDatabase, filter: &RecordFilter) -> Vec<StoredRecord> {
        database
            .query_records_filtered(filter, 100, 0)
            .expect("筛选查询应成功")
    }

    #[test]
    fn test_insert_and_query_records() {
        let path = temp_database_path("relog-record-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let ingest_time = utc_datetime(2026, Month::December, 7, 10, 0, 0);

        let id = insert_log(
            &database,
            Log {
                source: Some("fluent-bit".to_owned()),
                host: Some("node-1".to_owned()),
                app: "nginx".to_owned(),
                pid: Some("1234".to_owned()),
                level: Some(Level::Warn),
                msg: "request failed".to_owned(),
                fields: Some(json!({"path": "/api/x", "status": 500})),
                time: Some("2026-12-07T09:59:00Z".to_owned()),
            },
            "10.0.0.1",
            ingest_time,
        );
        assert!(id > 0);

        let records = database.recent_records(10).expect("应能查询日志");
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.id, id);
        assert_eq!(record.remote_ip, "10.0.0.1");
        assert_eq!(record.ingest_time, "2026-12-07T10:00:00Z");
        assert_eq!(record.log.source.as_deref(), Some("fluent-bit"));
        assert_eq!(record.log.host.as_deref(), Some("node-1"));
        assert_eq!(record.log.app, "nginx");
        assert_eq!(record.log.pid.as_deref(), Some("1234"));
        assert_eq!(record.log.level, Some(Level::Warn));
        assert_eq!(record.log.msg, "request failed");
        assert_eq!(
            record.log.fields.as_ref().unwrap()["status"].as_u64(),
            Some(500)
        );
        assert_eq!(
            record.log.fields.as_ref().unwrap()["path"].as_str(),
            Some("/api/x")
        );
        assert_eq!(record.log.time.as_deref(), Some("2026-12-07T09:59:00Z"));

        let second_id = insert_log(&database, sample_log("worker"), "127.0.0.1", ingest_time);
        assert!(second_id > id);
        assert_eq!(database.count_records().expect("应能统计日志数量"), 2);

        let records = database.recent_records(10).expect("应能再次查询日志");
        assert_eq!(records[0].id, second_id);
        assert_eq!(records[0].log.level, None);
        assert_eq!(records[0].log.fields, None);

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_ingest_time_is_rfc3339_with_millisecond_precision() {
        let path = temp_database_path("relog-rfc3339-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let ingest_time = utc_datetime(2026, Month::December, 7, 10, 0, 0)
            .replace_nanosecond(123_456_789)
            .expect("纳秒应合法");

        insert_log(&database, sample_log("rfc3339"), "127.0.0.1", ingest_time);

        let records = database.recent_records(1).expect("应能查询日志");
        assert_eq!(records[0].ingest_time, "2026-12-07T10:00:00.123Z");

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_query_records_with_filters() {
        let path = temp_database_path("relog-filter-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let first_time = utc_datetime(2024, Month::January, 1, 10, 0, 0);
        let second_time = utc_datetime(2024, Month::January, 1, 11, 0, 0);
        let third_time = utc_datetime(2024, Month::January, 1, 12, 0, 0);

        insert_log(
            &database,
            Log {
                source: Some("source-a".to_owned()),
                host: Some("host-a".to_owned()),
                app: "app-a".to_owned(),
                pid: Some("100".to_owned()),
                level: Some(Level::Info),
                msg: "first message".to_owned(),
                fields: Some(json!({"note": "first message"})),
                time: Some("2024-01-01T09:00:00Z".to_owned()),
            },
            "10.0.0.1",
            first_time,
        );
        insert_log(
            &database,
            Log {
                source: Some("source-b".to_owned()),
                host: Some("host-b".to_owned()),
                app: "app-b".to_owned(),
                pid: Some("200".to_owned()),
                level: Some(Level::Error),
                msg: "second message".to_owned(),
                fields: Some(json!({"note": "second message"})),
                time: Some("2024-01-01T10:00:00Z".to_owned()),
            },
            "10.0.0.2",
            second_time,
        );
        insert_log(&database, sample_log("app-c"), "10.0.0.3", third_time);

        assert_eq!(query(&database, &RecordFilter::default()).len(), 3);

        let records = query(
            &database,
            &RecordFilter {
                level: vec![Level::Info as u8],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].log.app, "app-a");

        let records = query(
            &database,
            &RecordFilter {
                app: vec!["app-b".to_owned()],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].log.level, Some(Level::Error));

        let records = query(
            &database,
            &RecordFilter {
                source: vec!["source-a".to_owned()],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);

        let records = query(
            &database,
            &RecordFilter {
                host: vec!["host-b".to_owned()],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].log.app, "app-b");

        let records = query(
            &database,
            &RecordFilter {
                msg: vec!["first message".to_owned()],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].log.app, "app-a");

        let records = query(
            &database,
            &RecordFilter {
                pid: vec!["200".to_owned()],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);

        let records = query(
            &database,
            &RecordFilter {
                remote_ip: vec!["10.0.0.2".to_owned()],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);

        let records = query(
            &database,
            &RecordFilter {
                keyword: Some("second".to_owned()),
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].log.app, "app-b");

        let records = query(
            &database,
            &RecordFilter {
                keyword: Some("app-c".to_owned()),
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);

        let records = query(
            &database,
            &RecordFilter {
                keyword: Some("host-b".to_owned()),
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);

        let records = query(
            &database,
            &RecordFilter {
                start: Some("2000-01-01 00:00:00".to_owned()),
                end: Some("2100-01-01 00:00:00".to_owned()),
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 3);

        let records = query(
            &database,
            &RecordFilter {
                start: Some("2999-01-01 00:00:00".to_owned()),
                ..RecordFilter::default()
            },
        );
        assert!(records.is_empty());

        let records = query(
            &database,
            &RecordFilter {
                start: Some("2024-01-01T10:30:00Z".to_owned()),
                end: Some("2024-01-01T12:30:00Z".to_owned()),
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 2);

        let records = query(
            &database,
            &RecordFilter {
                level: vec![Level::Error as u8, Level::Info as u8],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 2);

        let records = query(
            &database,
            &RecordFilter {
                app: vec!["app-a".to_owned(), "app-b".to_owned()],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 2);

        let records = query(
            &database,
            &RecordFilter {
                level: vec![Level::Info as u8],
                app: vec!["app-a".to_owned()],
                ..RecordFilter::default()
            },
        );
        assert_eq!(records.len(), 1);

        let records = query(
            &database,
            &RecordFilter {
                level: vec![Level::Error as u8],
                app: vec!["app-a".to_owned()],
                ..RecordFilter::default()
            },
        );
        assert!(records.is_empty());

        let count = database
            .count_records_filtered(&RecordFilter {
                level: vec![Level::Error as u8, Level::Info as u8],
                ..RecordFilter::default()
            })
            .expect("应能按多选条件统计");
        assert_eq!(count, 2);

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_cursor_query_returns_older_rows_and_respects_filter() {
        let path = temp_database_path("relog-cursor-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let time = utc_datetime(2026, Month::December, 7, 10, 0, 0);
        let ids: Vec<_> = (0..4)
            .map(|i| {
                insert_log(
                    &database,
                    sample_log(if i % 2 == 0 { "keep" } else { "skip" }),
                    "127.0.0.1",
                    time,
                )
            })
            .collect();

        let filter = RecordFilter {
            app: vec!["keep".to_owned()],
            ..RecordFilter::default()
        };
        let first = database
            .query_records_before_filtered(&filter, None, 1)
            .expect("首批查询应成功");
        assert_eq!(first.len(), 2, "多取一条用于判断后续是否有数据");
        assert_eq!(first[0].id, ids[2]);
        let older = database
            .query_records_before_filtered(&filter, Some(first[0].id), 1)
            .expect("游标查询应成功");
        assert_eq!(older[0].id, ids[0]);

        let newer = database
            .query_records_after_filtered(&filter, ids[0], 1)
            .expect("新日志游标查询应成功");
        assert_eq!(newer.len(), 1);
        assert_eq!(newer[0].id, ids[2]);

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_stats_records_filtered() {
        let path = temp_database_path("relog-stats-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");

        let samples = [
            (Level::Warn, "nginx", Some("web-01"), "10.0.0.1", (7, 15, 0)),
            (
                Level::Error,
                "nginx",
                Some("web-02"),
                "10.0.0.2",
                (7, 17, 30),
            ),
            (Level::Info, "api", Some("web-01"), "10.0.0.3", (8, 3, 0)),
        ];
        for (level, app, host, remote_ip, (day, hour, minute)) in samples {
            insert_log(
                &database,
                Log {
                    source: Some("fluent-bit".to_owned()),
                    host: host.map(str::to_owned),
                    app: app.to_owned(),
                    pid: None,
                    level: Some(level),
                    msg: "stats".to_owned(),
                    fields: None,
                    time: None,
                },
                remote_ip,
                utc_datetime(2026, Month::December, day, hour, minute, 0),
            );
        }
        insert_log(
            &database,
            sample_log("api"),
            "10.0.0.4",
            utc_datetime(2026, Month::December, 8, 4, 0, 0),
        );

        let stats = database
            .stats_records_filtered(&RecordFilter::default(), Bucket::Day, -480)
            .expect("应能统计日志");

        assert_eq!(stats.total, 4);
        assert_eq!(stats.apps, 2);
        assert_eq!(stats.hosts, 2);
        assert_eq!(stats.by_level.warn, 1);
        assert_eq!(stats.by_level.error, 1);
        assert_eq!(stats.by_level.info, 1);
        assert_eq!(stats.by_level.unknown, 1);
        assert_eq!(stats.by_level.total(), 4);

        assert_eq!(stats.buckets.len(), 2);
        assert_eq!(stats.buckets[0].date, "2026-12-07");
        assert_eq!(stats.buckets[0].total, 1);
        assert_eq!(stats.buckets[0].levels.warn, 1);
        assert_eq!(stats.buckets[1].date, "2026-12-08");
        assert_eq!(stats.buckets[1].total, 3);
        assert_eq!(stats.buckets[1].levels.error, 1);
        assert_eq!(stats.buckets[1].levels.info, 1);
        assert_eq!(stats.buckets[1].levels.unknown, 1);

        let hourly = database
            .stats_records_filtered(&RecordFilter::default(), Bucket::Hour, -480)
            .expect("应能按小时统计");
        assert_eq!(hourly.buckets[0].date, "2026-12-07T23:00:00");
        assert_eq!(hourly.buckets[1].date, "2026-12-08T01:00:00");

        let weekly = database
            .stats_records_filtered(&RecordFilter::default(), Bucket::Week, -480)
            .expect("应能按周统计");
        assert_eq!(weekly.buckets.len(), 1);
        assert_eq!(weekly.buckets[0].date, "2026-12-07");
        assert_eq!(weekly.buckets[0].total, 4);

        let monthly = database
            .stats_records_filtered(&RecordFilter::default(), Bucket::Month, -480)
            .expect("应能按月统计");
        assert_eq!(monthly.buckets.len(), 1);
        assert_eq!(monthly.buckets[0].date, "2026-12");

        let filtered = database
            .stats_records_filtered(
                &RecordFilter {
                    level: vec![Level::Warn as u8],
                    ..RecordFilter::default()
                },
                Bucket::Day,
                -480,
            )
            .expect("应能按筛选条件统计");
        assert_eq!(filtered.total, 1);
        assert_eq!(filtered.apps, 1);
        assert_eq!(filtered.hosts, 1);
        assert_eq!(filtered.by_level.warn, 1);
        assert_eq!(filtered.buckets.len(), 1);

        drop(database);
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod extractor {
    use crate::{
        database::RecordFilter,
        extractor::{LogsQuery, StatsQuery},
        model::{log::Level, stats::Bucket},
    };

    #[test]
    fn test_multi_value_query_parameters() {
        let query = LogsQuery::from_pairs(vec![
            ("level".to_owned(), "warn,error".to_owned()),
            ("app".to_owned(), "app-a".to_owned()),
            ("app".to_owned(), "app-b".to_owned()),
            ("pid".to_owned(), "100".to_owned()),
            ("host".to_owned(), "web-01".to_owned()),
            ("msg".to_owned(), "timeout".to_owned()),
            ("source".to_owned(), "fluent-bit".to_owned()),
            ("remote_ip".to_owned(), "10.0.0.1".to_owned()),
        ])
        .expect("多值参数应能解析");

        let filter = RecordFilter::from(query);

        assert_eq!(filter.level, vec![2, 1]);
        assert_eq!(filter.app, vec!["app-a".to_owned(), "app-b".to_owned()]);
        assert_eq!(filter.pid, vec!["100".to_owned()]);
        assert_eq!(filter.host, vec!["web-01".to_owned()]);
        assert_eq!(filter.msg, vec!["timeout".to_owned()]);
        assert_eq!(filter.source, vec!["fluent-bit".to_owned()]);
        assert_eq!(filter.remote_ip, vec!["10.0.0.1".to_owned()]);
    }

    #[test]
    fn test_keyword_and_time_aliases() {
        let query = LogsQuery::from_pairs(vec![
            ("q".to_owned(), "error".to_owned()),
            ("from".to_owned(), "2026-01-01 00:00:00".to_owned()),
            ("to".to_owned(), "2026-12-31 23:59:59".to_owned()),
        ])
        .expect("查询参数应能解析");

        let filter = RecordFilter::from(query);

        assert_eq!(filter.keyword.as_deref(), Some("error"));
        assert_eq!(filter.start.as_deref(), Some("2026-01-01 00:00:00"));
        assert_eq!(filter.end.as_deref(), Some("2026-12-31 23:59:59"));
    }

    #[test]
    fn test_invalid_level() {
        let error = LogsQuery::from_pairs(vec![("level".to_owned(), "bogus".to_owned())])
            .expect_err("非法 level 应返回错误");

        assert!(error.to_string().contains("level"));
    }

    #[test]
    fn test_stats_defaults() {
        let (filter, bucket, offset) = StatsQuery::from_pairs(Vec::new())
            .expect("统计默认参数应可用")
            .into_parts();

        assert_eq!(bucket, Bucket::Day);
        assert_eq!(offset, 0);
        assert!(filter.level.is_empty());
        assert!(filter.start.is_none());
        assert!(filter.end.is_none());
    }

    #[test]
    fn test_stats_bucket_offset_and_filters() {
        let (filter, bucket, offset) = StatsQuery::from_pairs(vec![
            ("bucket".to_owned(), "HOUR".to_owned()),
            ("offset".to_owned(), "-480".to_owned()),
            ("level".to_owned(), "warn".to_owned()),
            ("app".to_owned(), "nginx".to_owned()),
            ("start".to_owned(), "2026-12-07T00:00:00Z".to_owned()),
        ])
        .expect("统计参数应能解析")
        .into_parts();

        assert_eq!(bucket, Bucket::Hour);
        assert_eq!(offset, -480);
        assert_eq!(filter.level, vec![Level::Warn as u8]);
        assert_eq!(filter.app, vec!["nginx".to_owned()]);
        assert_eq!(filter.start.as_deref(), Some("2026-12-07T00:00:00Z"));
    }

    #[test]
    fn test_stats_invalid_bucket_and_offset() {
        let error = StatsQuery::from_pairs(vec![("bucket".to_owned(), "year".to_owned())])
            .expect_err("非法 bucket 应返回错误");
        assert!(error.to_string().contains("bucket"));

        let error = StatsQuery::from_pairs(vec![("offset".to_owned(), "abc".to_owned())])
            .expect_err("非整数 offset 应返回错误");
        assert!(error.to_string().contains("offset"));

        let error = StatsQuery::from_pairs(vec![("offset".to_owned(), "900".to_owned())])
            .expect_err("越界 offset 应返回错误");
        assert!(error.to_string().contains("offset"));
    }
}

#[cfg(test)]
mod error {
    use axum::{http::StatusCode, response::IntoResponse};

    use crate::error::{DatabaseError, Error, QueryError};

    #[test]
    fn test_error_status_mapping() {
        let response = Error::Query(QueryError::Invalid("bad".to_owned())).into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let response = Error::Validation("bad".to_owned()).into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let response = Error::Database(DatabaseError::CreateDataDir {
            source: std::io::Error::other("boom"),
        })
        .into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}

#[cfg(test)]
mod pagination {
    use crate::{extractor::LogsQuery, model::response::PageResponse};

    #[test]
    fn test_default_page_and_size() {
        let query = LogsQuery::from_pairs(Vec::new()).expect("默认分页参数应可用");

        assert_eq!(query.page(), 1);
        assert_eq!(query.size(), 100);
        assert_eq!(query.offset(), 0);
    }

    #[test]
    fn test_custom_page_and_size() {
        let query = LogsQuery::from_pairs(vec![
            ("page".to_owned(), "2".to_owned()),
            ("size".to_owned(), "25".to_owned()),
        ])
        .expect("分页参数应能解析");

        assert_eq!(query.page(), 2);
        assert_eq!(query.size(), 25);
        assert_eq!(query.offset(), 25);
    }

    #[test]
    fn test_invalid_page_and_size() {
        let error = LogsQuery::from_pairs(vec![("page".to_owned(), "0".to_owned())])
            .expect_err("page=0 应被拒绝");
        assert_eq!(error.to_string(), "page 必须大于 0");

        let error = LogsQuery::from_pairs(vec![("size".to_owned(), "501".to_owned())])
            .expect_err("size=501 应被拒绝");
        assert!(error.to_string().contains("1~500"));
    }

    #[test]
    fn test_page_response_serialization() {
        let response = PageResponse {
            page: 2,
            size: 10,
            total: 25,
            data: Vec::new(),
        };

        let value = serde_json::to_value(&response).expect("应能序列化");

        assert_eq!(value["page"].as_u64(), Some(2));
        assert_eq!(value["size"].as_u64(), Some(10));
        assert_eq!(value["total"].as_u64(), Some(25));
        assert!(value["data"].as_array().is_some_and(|data| data.is_empty()));
        assert!(value.get("has_more").is_none());
    }

    #[test]
    fn test_before_id_cursor_is_parsed() {
        let query = LogsQuery::from_pairs(vec![("before_id".to_owned(), "42".to_owned())])
            .expect("游标应能解析");
        assert_eq!(query.before_id(), Some(42));
    }
}

#[cfg(test)]
mod router {
    use std::{
        net::SocketAddr,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    use axum::{
        Router,
        body::{Body, to_bytes},
        extract::ConnectInfo,
        http::{HeaderValue, Request, StatusCode, header::SET_COOKIE},
        response::Response,
    };
    use serde_json::{Value, json};
    use time::{Date, Month, PrimitiveDateTime, Time};
    use tower::ServiceExt;

    use crate::{
        auth::AuthConfig,
        database::LogDatabase,
        model::log::{Level, Log, Record},
        router,
    };

    const TEST_USER: &str = "tester";
    const TEST_PASSWORD: &str = "tester-password";
    const TEST_SECRET: &str = "router-test-secret-with-at-least-32-bytes";

    fn temp_database_path(prefix: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("系统时间应晚于 UNIX_EPOCH")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("{prefix}-{}-{unique}.duckdb", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn auth_config() -> AuthConfig {
        AuthConfig::new(TEST_USER, TEST_PASSWORD, TEST_SECRET).expect("鉴权配置应有效")
    }

    fn app(database: LogDatabase) -> Router {
        router::builder(router::AppState {
            db: database,
            auth: auth_config(),
        })
    }

    /// 构造已登录请求使用的 Cookie 头。
    fn auth_cookie() -> HeaderValue {
        let token = auth_config().issue_token(TEST_USER).expect("应能创建令牌");
        HeaderValue::try_from(format!("relog_token={token}")).expect("Cookie 应合法")
    }

    async fn body_json(response: Response) -> Value {
        let bytes = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("应能读取响应体");
        serde_json::from_slice(&bytes).expect("响应体应为 JSON")
    }

    #[tokio::test]
    async fn test_ingest_and_list_records() {
        let path = temp_database_path("relog-router-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let app = app(database.clone());

        let payload = json!({
            "source": "fluent-bit",
            "host": "web-01",
            "app": "nginx",
            "pid": "1234",
            "level": "warn",
            "msg": "request failed",
            "fields": {"path": "/api/x", "status": 500},
            "timestamp": "2026-12-07T10:00:00Z"
        });

        let mut request = Request::post("/api/logs")
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .expect("应能构造请求");
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 5000))));

        let response = app.clone().oneshot(request).await.expect("上报请求应成功");
        assert_eq!(response.status(), StatusCode::CREATED);
        let value = body_json(response).await;
        assert!(value["id"].as_i64().expect("响应应包含 id") > 0);

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/logs?level=warn&app=nginx&host=web-01&msg=request")
                    .header("cookie", auth_cookie())
                    .body(Body::empty())
                    .expect("应能构造请求"),
            )
            .await
            .expect("查询请求应成功");
        assert_eq!(response.status(), StatusCode::OK);
        let value = body_json(response).await;
        assert_eq!(value["total"].as_u64(), Some(1));
        assert_eq!(value["data"][0]["remote_ip"], "127.0.0.1");
        assert_eq!(value["data"][0]["log"]["level"], "warn");
        assert_eq!(value["data"][0]["log"]["host"], "web-01");
        assert_eq!(value["data"][0]["log"]["msg"], "request failed");
        assert!(
            value["data"][0]["ingest_time"]
                .as_str()
                .is_some_and(|ingest_time| ingest_time.contains('T') && ingest_time.ends_with('Z'))
        );
        assert_eq!(
            value["data"][0]["log"]["fields"]["status"].as_u64(),
            Some(500)
        );

        let response = app
            .oneshot(
                Request::get("/api/count?level=warn")
                    .header("cookie", auth_cookie())
                    .body(Body::empty())
                    .expect("应能构造请求"),
            )
            .await
            .expect("统计请求应成功");
        assert_eq!(response.status(), StatusCode::OK);
        let value = body_json(response).await;
        assert_eq!(value.as_u64(), Some(1));

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn test_ingest_rejects_empty_app() {
        let path = temp_database_path("relog-router-validation-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let app = app(database.clone());

        let mut request = Request::post("/api/logs")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"app":"   ","msg":"ok"}"#))
            .expect("应能构造请求");
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 5000))));

        let response = app.oneshot(request).await.expect("请求应返回响应");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn test_ingest_rejects_empty_msg() {
        let path = temp_database_path("relog-router-validation-msg-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let app = app(database.clone());

        let mut request = Request::post("/api/logs")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"app":"worker","msg":"   "}"#))
            .expect("应能构造请求");
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 5000))));

        let response = app.oneshot(request).await.expect("请求应返回响应");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn test_stats_endpoint() {
        let path = temp_database_path("relog-router-stats-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let ingest_time = PrimitiveDateTime::new(
            Date::from_calendar_date(2026, Month::December, 7).expect("日期应合法"),
            Time::from_hms(15, 0, 0).expect("时间应合法"),
        )
        .assume_utc();
        database
            .insert_record(&Record::new(
                Log {
                    source: Some("fluent-bit".to_owned()),
                    host: Some("web-01".to_owned()),
                    app: "nginx".to_owned(),
                    pid: None,
                    level: Some(Level::Warn),
                    msg: "stats".to_owned(),
                    fields: None,
                    time: None,
                },
                ingest_time,
                "10.0.0.1".to_owned(),
            ))
            .expect("应能写入测试日志");

        let app = app(database.clone());
        let response = app
            .clone()
            .oneshot(
                Request::get(
                    "/api/stats?start=2026-12-07T00:00:00Z&end=2026-12-09T00:00:00Z&bucket=day&offset=-480",
                )
                .header("cookie", auth_cookie())
                .body(Body::empty())
                .expect("应能构造请求"),
            )
            .await
            .expect("统计请求应成功");
        assert_eq!(response.status(), StatusCode::OK);

        let value = body_json(response).await;
        assert_eq!(value["total"].as_u64(), Some(1));
        assert_eq!(value["apps"].as_u64(), Some(1));
        assert_eq!(value["hosts"].as_u64(), Some(1));
        assert_eq!(value["by_level"]["warn"].as_u64(), Some(1));
        assert!(value["by_level"].get("fatal").is_none());
        assert_eq!(value["buckets"][0]["date"], "2026-12-07");
        assert_eq!(value["buckets"][0]["total"].as_u64(), Some(1));
        assert_eq!(value["buckets"][0]["levels"]["warn"].as_u64(), Some(1));

        for uri in ["/api/stats?bucket=year", "/api/stats?offset=900"] {
            let response = app
                .clone()
                .oneshot(
                    Request::get(uri)
                        .header("cookie", auth_cookie())
                        .body(Body::empty())
                        .expect("应能构造请求"),
                )
                .await
                .expect("请求应返回响应");
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn test_login_sets_secure_cookie_only_over_https() {
        let path = temp_database_path("relog-router-cookie-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let app = app(database.clone());
        let payload = json!({ "username": TEST_USER, "password": TEST_PASSWORD }).to_string();

        // 直连 HTTP：Cookie 不带 Secure，否则浏览器不会保存
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/login")
                    .header("content-type", "application/json")
                    .body(Body::from(payload.clone()))
                    .expect("应能构造请求"),
            )
            .await
            .expect("登录请求应成功");
        let cookie = response
            .headers()
            .get(SET_COOKIE)
            .expect("登录响应应设置 Cookie")
            .to_str()
            .expect("Cookie 应为 ASCII")
            .to_owned();
        assert!(!cookie.contains("Secure"));

        // 反向代理声明 HTTPS：Cookie 带 Secure
        let response = app
            .oneshot(
                Request::post("/api/login")
                    .header("content-type", "application/json")
                    .header("x-forwarded-proto", "https")
                    .body(Body::from(payload))
                    .expect("应能构造请求"),
            )
            .await
            .expect("登录请求应成功");
        let cookie = response
            .headers()
            .get(SET_COOKIE)
            .expect("登录响应应设置 Cookie")
            .to_str()
            .expect("Cookie 应为 ASCII")
            .to_owned();
        assert!(cookie.contains("; Secure"));

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn test_spa_fallback_serves_index_and_keeps_api_404() {
        let path = temp_database_path("relog-router-spa-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let app = app(database.clone());

        // history 路由的深链接回退到 index.html
        let response = app
            .clone()
            .oneshot(
                Request::get("/log")
                    .body(Body::empty())
                    .expect("应能构造请求"),
            )
            .await
            .expect("请求应返回响应");
        assert_eq!(response.status(), StatusCode::OK);
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        assert!(content_type.starts_with("text/html"));
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("应能读取响应体");
        assert!(String::from_utf8_lossy(&body).contains("<div id=\"app\">"));

        // 未匹配的 API 路径仍返回 404，不会被 SPA 回退
        let response = app
            .oneshot(
                Request::get("/api/unknown")
                    .body(Body::empty())
                    .expect("应能构造请求"),
            )
            .await
            .expect("请求应返回响应");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        drop(database);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn test_login_and_protected_routes() {
        let path = temp_database_path("relog-router-auth-test");
        let database = LogDatabase::open(&path).expect("应能打开测试数据库");
        let app = app(database.clone());

        // 未登录访问受保护接口应返回 401
        let response = app
            .clone()
            .oneshot(
                Request::get("/api/count")
                    .body(Body::empty())
                    .expect("应能构造请求"),
            )
            .await
            .expect("请求应返回响应");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        // 凭证错误应返回 401
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({ "username": TEST_USER, "password": "wrong" }).to_string(),
                    ))
                    .expect("应能构造请求"),
            )
            .await
            .expect("请求应返回响应");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        // 登录成功后返回 HttpOnly 的令牌 Cookie
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/login")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({ "username": TEST_USER, "password": TEST_PASSWORD }).to_string(),
                    ))
                    .expect("应能构造请求"),
            )
            .await
            .expect("登录请求应成功");
        assert_eq!(response.status(), StatusCode::OK);
        let set_cookie = response
            .headers()
            .get(SET_COOKIE)
            .expect("登录响应应设置 Cookie")
            .to_str()
            .expect("Cookie 应为 ASCII");
        assert!(set_cookie.contains("relog_token="));
        assert!(set_cookie.contains("HttpOnly"));
        let cookie = set_cookie.split(';').next().expect("Cookie 应包含键值对");

        // 携带 Cookie 后可以访问受保护接口
        let response = app
            .clone()
            .oneshot(
                Request::get("/api/auth")
                    .header("cookie", cookie)
                    .body(Body::empty())
                    .expect("应能构造请求"),
            )
            .await
            .expect("请求应返回响应");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body_json(response).await["authenticated"], true);

        // 退出登录会清除 Cookie
        let response = app
            .oneshot(
                Request::post("/api/logout")
                    .body(Body::empty())
                    .expect("应能构造请求"),
            )
            .await
            .expect("请求应返回响应");
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let clear_cookie = response
            .headers()
            .get(SET_COOKIE)
            .expect("退出响应应清除 Cookie")
            .to_str()
            .expect("Cookie 应为 ASCII");
        assert!(clear_cookie.contains("Max-Age=0"));

        drop(database);
        let _ = std::fs::remove_file(&path);
    }
}
