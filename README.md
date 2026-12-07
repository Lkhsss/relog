# relog

基于 axum + DuckDB 的日志收集与查询面板。客户端通过 HTTP 上报日志，服务端补充
入库时间与来源 IP 后写入 DuckDB，前端通过查询接口读取。

## 运行

```bash
cargo run
```

- 面板地址：<http://127.0.0.1:8080>（debug 构建监听 `127.0.0.1`，release 构建监听 `0.0.0.0`）
- 数据库文件：`./data/relog.duckdb`

## 数据模型

上报的一条日志：

| 字段 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |
| `source` | string | 否 | 日志来源类型，如 `fluent-bit`、`docker` |
| `host` | string | 否 | 主机名，可由发送端指定 |
| `app` | string | 是 | 应用或服务名，不能为空 |
| `pid` | string | 否 | 进程 ID |
| `level` | string / number | 否 | `fatal`/`error`/`warn`/`info`/`debug`/`trace` 或 `0~5` |
| `msg` | string | 是 | 日志信息，不能为空 |
| `fields` | object | 否 | 原始日志中的结构化键值对 |
| `timestamp` | string | 否 | 发送端声称的时间 |

服务端落库时会额外写入 `id`、`ingest_time`（入库时间，RFC 3339 格式，如
`2026-12-07T10:00:00.123Z`）和 `remote_ip`（来源 IP）。

## API

### 上报日志

```bash
curl -X POST http://127.0.0.1:8080/api/logs \
  -H "Content-Type: application/json" \
  -d '{
    "source": "fluent-bit",
    "host": "web-01",
    "app": "nginx",
    "pid": "1234",
    "level": "warn",
    "msg": "request failed",
    "fields": {"path": "/api/x", "status": 500},
    "timestamp": "2026-12-07T10:00:00Z"
  }'
```

成功返回 `201 Created`：

```json
{ "id": 1 }
```

### 查询日志

- `GET /api/logs`：分页查询日志，响应为 `{ page, size, total, data }`。
- `GET /api/count`：按相同筛选条件统计日志数量，响应为数字。

查询参数（多值可用 `,` 分隔或重复传递）：

| 参数 | 说明 |
| --- | --- |
| `page` / `size` | 页码（默认 1）与每页条数（默认 100，最大 500） |
| `level` | 日志等级，`0~5` 或名称/缩写（如 `warn`、`error`） |
| `source` / `host` / `app` / `pid` / `msg` / `remote_ip` | 文本包含匹配 |
| `keyword` | 全文关键字（搜索来源、主机名、应用、进程号、日志信息、结构化字段、发送端时间与来源 IP） |
| `start` / `end` | 入库时间范围，支持 `2026-12-01 00:00:00` 或 RFC 3339（如 `2026-12-01T00:00:00Z`） |

