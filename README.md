# relog

基于 axum + DuckDB 的日志收集与查询面板。客户端通过 HTTP 上报日志，服务端补充
入库时间与来源 IP 后写入 DuckDB，前端通过查询接口读取。

## 运行

```bash
cargo run
```

- 面板地址：<http://127.0.0.1:8080>（debug 构建监听 `127.0.0.1`，release 构建监听 `0.0.0.0`）
- 数据库文件：`./data/relog.duckdb`

部署与日志接入（Docker、rsyslog）见 [CONFIGURATION.md](./CONFIGURATION.md)。

部署与日志接入（Docker、rsyslog）见 [CONFIGURATION.md](./CONFIGURATION.md)。

## 鉴权配置

登录接口为 `POST /api/login`，通过 Cookie 下发 JWT，受保护接口需要携带该 Cookie。

| 环境变量 | 必需 | 说明 |
| --- | --- | --- |
| `RELOG_USERNAME` | 是 | 登录用户名 |
| `RELOG_PASSWORD` | 是 | 登录密码 |
| `RELOG_JWT_SECRET` | 否 | 指定 JWT 密钥（至少 32 字节）；不设置时首次启动随机生成并保存在数据库 `settings` 表中 |
| `RELOG_COOKIE_SECURE` | 否 | Cookie 是否带 `Secure`；缺省时按请求协议自动判断（HTTP 不带、`X-Forwarded-Proto: https` 时带） |

> 未启用 HTTPS 时浏览器会**直接丢弃**带 `Secure` 的 Cookie，表现为登录接口返回 200 但随后
> `/api/auth` 仍是 401。若自行以 HTTP 方式暴露服务，需保证 `RELOG_COOKIE_SECURE=false`
> （或让反向代理传递 `X-Forwarded-Proto`）。生产环境建议配置 HTTPS：否则用户名与密码会以明文传输。

`POST /api/logs` 保持公开，供 fluent-bit 等采集端直接上报。

## Docker

```bash
docker build -t relog .
docker run -d --name relog \
  -p 8080:8080 \
  -e RELOG_USERNAME=admin \
  -e RELOG_PASSWORD='change-me' \
  -v "$PWD/data:/app/data" \
  relog
```

- 镜像为多阶段构建：前端在 `node` 阶段由 pnpm 构建，产物 `template/dist` 由 Rust 的 `build.rs`
  通过 memory-serve 嵌入二进制，运行镜像只包含二进制与 `data` 目录。
- 容器以 UID `10001` 的非 root 用户运行，挂载的 `data` 目录需对该用户可写。
- 反向代理终止 TLS 时，请传递 `X-Forwarded-Proto $scheme`，否则 Cookie 不会带 `Secure`。
- 推送 `main` 分支或 `v*` 标签时，[Docker-build.yml](.github/workflows/Docker-build.yml)
  会构建并推送 `ghcr.io/<owner>/<repo>` 镜像（PR 仅构建验证，不推送）。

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
| `time` | string | 否 | 发送端声称的时间 |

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
    "time": "2026-12-07T10:00:00Z"
  }'
```

成功返回 `201 Created`：

```json
{ "id": 1 }
```

### 查询日志

- `GET /api/logs`：默认按 `page/size` 分页，响应为 `{ page, size, total, data }`。游标模式响应为 `{ total, data, has_more, next_cursor }`，忽略 `page`。日志预览按视口高度自动填充首批，向下滚动时继续加载更早日志。
- `GET /api/count`：按相同筛选条件统计日志数量，响应为数字。

查询参数（多值可用 `,` 分隔或重复传递）：

| 参数 | 说明 |
| --- | --- |
| `page` / `size` | 页码（默认 1）与每页条数（默认 100，最大 500） |
| `before_id` | 倒序查询更旧日志；`0` 表示获取最新一批，后续传上一响应的 `next_cursor` |
| `after_id` | 正序查询更新日志；`latest` 表示获取最新一批，后续传上一响应的 `next_cursor`。即使 `has_more=false`，也可用该游标检查随后入库的日志 |
| `level` | 日志等级，`0~5` 或名称/缩写（如 `warn`、`error`） |
| `source` / `host` / `app` / `pid` / `msg` / `remote_ip` | 文本包含匹配 |
| `keyword` | 全文关键字（搜索来源、主机名、应用、进程号、日志信息、结构化字段、发送端时间与来源 IP） |
| `start` / `end` | 入库时间范围，支持 `2026-12-01 00:00:00` 或 RFC 3339（如 `2026-12-01T00:00:00Z`） |

### 聚合统计

- `GET /api/stats`：按筛选条件返回总量、等级分布、应用/主机数与分桶统计。

该接口复用上面的全部筛选参数，并额外支持：

| 参数 | 说明 |
| --- | --- |
| `bucket` | 分桶粒度：`hour` / `day` / `week` / `month`，默认 `day` |
| `offset` | 时区偏移（分钟），采用 JS `Date#getTimezoneOffset()` 语义，如 UTC+8 传 `-480`，默认 `0` |

响应示例：

```json
{
  "total": 123,
  "by_level": { "fatal": 1, "error": 2, "warn": 3, "info": 4, "debug": 5, "trace": 6 },
  "apps": 3,
  "hosts": 2,
  "buckets": [
    { "date": "2026-12-07", "total": 40, "levels": { "warn": 40 } }
  ]
}
```

- `total`：筛选范围内的日志总数，包含未设置等级的日志。
- `by_level` / 桶内 `levels`：只输出非零等级；未设置等级的日志计入 `unknown`。
- `apps` / `hosts`：`app` / `host` 的去重计数，NULL 不计入。
- `buckets`：只返回有数据的桶，按时间升序。`date` 为本地时间的桶起点：
  - `hour`：`YYYY-MM-DDTHH:00:00`
  - `day` / `week`：`YYYY-MM-DD`（`week` 以周一为起点）
  - `month`：`YYYY-MM`
- `start` / `end` 缺省时不限制时间范围。

