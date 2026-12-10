# ReLog 配置手册

本手册面向部署与日志接入：如何用 Docker 运行 ReLog，以及如何把 **Docker 容器日志**和
**rsyslog** 采集到的日志发送回 ReLog。

- ReLog 只有一个写入接口：`POST /api/logs`（无需登录，供采集端调用）。
- 查询与面板接口需要登录，登录通过 `POST /api/login` 换取 Cookie。
- 完整字段说明见 [README.md](./README.md#数据模型)，环境变量见 [README.md](./README.md#鉴权配置)。

---

## 1. 用 Docker 部署

### 1.1 最小运行

```bash
mkdir -p ./data
sudo chown -R 10001:10001 ./data   # 容器以 UID 10001 运行

docker run -d --name relog \
  --restart unless-stopped \
  -p 8080:8080 \
  -e RELOG_USERNAME=admin \
  -e RELOG_PASSWORD='change-me' \
  -v "$PWD/data:/app/data" \
  ghcr.io/lkhsss/relog:latest
```

- 监听端口固定为 `8080`（release 构建监听 `0.0.0.0`）。
- 镜像地址中的 `lkhsss` 是 GitHub 用户名，实际使用时按你的仓库 owner 替换。
- 数据库文件为容器内 `/app/data/relog.duckdb`，必须挂载持久化，否则重建容器会丢数据。
- 数据目录必须对 UID `10001` 可写，否则启动时报「无法打开 DuckDB 数据库」。

### 1.2 docker compose

```yaml
services:
  relog:
    image: ghcr.io/lkhsss/relog:latest
    container_name: relog
    restart: unless-stopped
    ports:
      - "8080:8080"
    environment:
      RELOG_USERNAME: admin
      RELOG_PASSWORD: ${RELOG_PASSWORD:?请先设置 RELOG_PASSWORD}
      # 可选：显式指定 JWT 密钥（至少 32 字节）
      # RELOG_JWT_SECRET: ${RELOG_JWT_SECRET}
      # 可选：强制 Cookie 是否带 Secure，缺省按请求协议自动判断
      # RELOG_COOKIE_SECURE: "true"
    volumes:
      - ./data:/app/data
```

```bash
install -d -o 10001 -g 10001 ./data
RELOG_PASSWORD='change-me' docker compose up -d
```

### 1.3 反向代理与 HTTPS

Nginx 示例（TLS 在此终止）：

```nginx
server {
    listen 443 ssl;
    server_name relog.example.com;

    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-Proto $scheme;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    }
}
```

- 必须转发 `X-Forwarded-Proto`，ReLog 才会给登录 Cookie 加 `Secure`（也可用
  `RELOG_COOKIE_SECURE=true` 强制）。
- 未启用 HTTPS 时 Cookie 不能带 `Secure`，ReLog 会自动判断；此时**密码与日志内容都是明文传输**，
  只适合内网。
- 经代理访问时，日志里的 `remote_ip` 记录的是代理地址（ReLog 使用 TCP 对端 IP）。

### 1.4 升级

```bash
docker compose pull
docker compose up -d
```

`./data` 挂载不变，登录状态与 JWT 密钥都会保留（密钥存在数据库 `settings` 表中）。

---

## 2. 上报接口约定

```bash
curl -i -X POST http://127.0.0.1:8080/api/logs \
  -H 'Content-Type: application/json' \
  -d '{
    "source": "rsyslog",
    "host": "web-01",
    "app": "nginx",
    "pid": "1234",
    "level": "warn",
    "msg": "request failed",
    "fields": {"status": 500},
    "time": "2026-12-10T08:00:00Z"
  }'
```

成功返回 `201 Created` 与 `{"id": 1}`。

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `app` | 是 | 应用/服务名，**不能为空字符串** |
| `msg` | 是 | 日志内容，不能为空 |
| `host` / `pid` / `source` | 否 | 字符串 |
| `level` | 否 | `fatal`/`error`/`warn`/`info`/`debug`/`trace` 或 `0~5`；无法识别会返回 422 |
| `fields` | 否 | 任意 JSON 对象，前端可按关键字搜索 |
| `time` | 否 | 发送端时间（RFC 3339 字符串） |

常见失败码：

| 状态码 | 含义 |
| --- | --- |
| `400` | `app` 或 `msg` 为空 |
| `415` | `Content-Type` 不是 `application/json` |
| `422` | JSON 字段类型错误或 `level` 无法识别 |
| `401` | 调用了受保护接口（查询类接口）且未登录 |

> 写入接口是公开的。若 ReLog 暴露在公网，请在反向代理层限制 `/api/logs` 的来源 IP。

---

## 3. 接入 Docker 容器日志

Docker 的日志驱动没有「直接 POST JSON」的能力，所以链路是：

```text
容器 stdout/stderr ──► Docker syslog 日志驱动 ──► rsyslog ──► ReLog
```

也可以让应用/采集器直接调用 `POST /api/logs`（见 3.4）。

### 3.1 单容器：Docker 自带 syslog 驱动

```bash
docker run -d --name nginx \
  --log-driver=syslog \
  --log-opt syslog-address=tcp://192.168.1.10:514 \
  --log-opt syslog-format=rfc5424 \
  --log-opt tag=nginx \
  nginx:alpine
```

- `syslog-address` 指向**运行 rsyslog 的主机**，不是 ReLog。
- 优先用 `tcp://`，UDP 在流量大时会丢包。
- `tag` 会成为 rsyslog 的 `programname`（即 ReLog 的 `app`），建议显式设置。
- 注意：使用 `syslog` 驱动后，该容器**不能再 `docker logs`**（日志不再写入本地 json-file）。

### 3.2 compose 中按服务开启

```yaml
services:
  nginx:
    image: nginx:alpine
    logging:
      driver: syslog
      options:
        syslog-address: "tcp://192.168.1.10:514"
        syslog-format: "rfc5424"
        tag: "nginx"

  api:
    image: my-api:latest
    extra_hosts:
      - "host.docker.internal:host-gateway"   # Linux 下访问宿主机
    logging:
      driver: syslog
      options:
        syslog-address: "tcp://host.docker.internal:514"
        syslog-format: "rfc5424"
        tag: "my-api"
```

修改 `logging` 后需要重建容器（`docker compose up -d --force-recreate`）才生效。

### 3.3 全局默认（可选）

`/etc/docker/daemon.json`：

```json
{
  "log-driver": "syslog",
  "log-opts": {
    "syslog-address": "tcp://127.0.0.1:514",
    "syslog-format": "rfc5424"
  }
}
```

```bash
sudo systemctl restart docker
```

只影响**新建**的容器。全局切换会失去所有容器的 `docker logs` 能力，一般建议按服务配置。

### 3.4 应用直接上报

同一网络内的容器可以直接调用 ReLog，无需经过 rsyslog：

```bash
curl -X POST http://relog:8080/api/logs \
  -H 'content-type: application/json' \
  -d '{"app":"my-api","level":"info","msg":"started"}'
```

如果需要采集「已经在写 json-file 的容器日志」，可用 Fluent Bit / Vector 之类的采集器跟随
`/var/lib/docker/containers/*/*-json.log` 后转发到 `POST /api/logs`；此时注意用过滤器把
`msg`、`app` 映射到 ReLog 的字段名。

---

## 4. 接入 rsyslog

### 4.1 准备 omhttp 模块

ReLog 需要 JSON 请求体，rsyslog 用 `omhttp` 输出模块发送。先确认模块存在：

```bash
rsyslogd -v
ls /usr/lib/x86_64-linux-gnu/rsyslog/omhttp.so 2>/dev/null || ls /usr/lib64/rsyslog/omhttp.so
```

- Debian/Ubuntu 若源中提供：`sudo apt install rsyslog-omhttp`（或 `rsyslog-http`）。
- 部分发行版未打包该模块，可直接使用官方 rsyslog 镜像，或改用 4.5 的 `omprog` 方案。
- 模板中的 `format="jsonf"` 建议 rsyslog ≥ 8.35（Debian 12 自带的 8.2302 已满足）。

### 4.2 接收 syslog

`/etc/rsyslog.d/10-input.conf`：

```ini
module(load="imudp")
input(type="imudp" port="514")

module(load="imtcp")
input(type="imtcp" port="514")
```

若只想让 Docker 的日志进入 ReLog，可把输入直接绑定到专用 ruleset（写法见 4.4），
避免与本地日志混在一起：

```ini
input(type="imtcp" port="514" ruleset="relog_forward")
```

另外记得放行防火墙：`sudo ufw allow 514/tcp`，若使用 UDP 再加 `sudo ufw allow 514/udp`
（`firewalld` 用 `--add-port=514/tcp`）。

### 4.3 模板与发送动作

`/etc/rsyslog.d/20-relog.conf`（处理全部消息：本机 + 远程接收到的 syslog）：

```ini
module(load="omhttp")

template(name="relog_json" type="list" option.jsonftree="on") {
    constant(outname="source" value="rsyslog" format="jsonf")
    property(outname="host"  name="hostname" format="jsonf")
    property(outname="app"   name="$!relog_app" format="jsonf")
    property(outname="pid"   name="procid" format="jsonf" onEmpty="null")
    property(outname="level" name="syslogseverity-text" format="jsonf")
    property(outname="msg"   name="msg" format="jsonf")
    property(outname="time"  name="timereported" dateFormat="rfc3339" format="jsonf")
    property(outname="fields.syslogtag" name="syslogtag" format="jsonf")
    property(outname="fields.facility"  name="syslogfacility-text" format="jsonf")
}

# ReLog 要求 app 非空；programname 缺失时兜底
if $programname == "" then {
    set $!relog_app = "syslog";
} else {
    set $!relog_app = $programname;
}

# 失败时保持消息并重试，避免丢日志
*.* action(
    type="omhttp"
    server="relog.example.com"
    serverport="8080"
    restpath="api/logs"
    httpcontenttype="application/json"
    template="relog_json"
    useHttps="off"
    action.resumeRetryCount="-1"
    queue.type="linkedList"
    queue.size="10000"
    queue.discardMark="9500"
    queue.timeoutEnqueue="2000"
)
```

要点：

- `restpath="api/logs"` 不要以 `/` 开头，omhttp 会拼成 `http://server:port/api/logs`。
- **必须**设置 `httpcontenttype="application/json"`，否则 ReLog 返回 415。
- **不要开启 `batch`**：ReLog 一次只接受一个 JSON 对象，批量数组会被拒绝（422）。
- `jsonf` / `jsonftree` 会自动转义 `msg` 中的引号与换行，不要手写 JSON 字符串拼接。
- 若发行版自带的 rsyslog 不支持 `option.jsonftree`，把模板选项改成 `option.jsonf="on"`，
  并删除 `fields.*` 两行即可（其余字段不变）。
- `syslogseverity-text` 的取值与 ReLog 的等级对应关系见 4.6。

### 4.4 只转发 Docker 远程日志

如果不想把本机系统日志一起发到 ReLog，把输入绑定到专用 ruleset，并删掉 4.3 里的
`if ... set $!relog_app ...` 与 `*.* action(...)`，改用下面的写法：

```ini
module(load="omhttp")

template(name="relog_json" type="list" option.jsonftree="on") {
    constant(outname="source" value="rsyslog" format="jsonf")
    property(outname="host"  name="hostname" format="jsonf")
    property(outname="app"   name="$!relog_app" format="jsonf")
    property(outname="pid"   name="procid" format="jsonf" onEmpty="null")
    property(outname="level" name="syslogseverity-text" format="jsonf")
    property(outname="msg"   name="msg" format="jsonf")
    property(outname="time"  name="timereported" dateFormat="rfc3339" format="jsonf")
    property(outname="fields.syslogtag" name="syslogtag" format="jsonf")
    property(outname="fields.facility"  name="syslogfacility-text" format="jsonf")
}

ruleset(name="relog_forward") {
    if $programname == "" then {
        set $!relog_app = "syslog";
    } else {
        set $!relog_app = $programname;
    }

    action(
        type="omhttp"
        server="relog.example.com"
        serverport="8080"
        restpath="api/logs"
        httpcontenttype="application/json"
        template="relog_json"
        action.resumeRetryCount="-1"
        queue.type="linkedList"
        queue.size="10000"
    )
}
```

然后在 4.2 的输入上指定该 ruleset：

```ini
input(type="imtcp" port="514" ruleset="relog_forward")
input(type="imudp" port="514" ruleset="relog_forward")
```

`omhttp` 在 HTTP 5xx/连接失败时会挂起动作并在恢复后重发；`queue.*` 保证短暂断连期间不丢日志。

### 4.5 omhttp 不可用时：omprog 兜底

Debian/Ubuntu 未打包 omhttp 时，可用 `omprog` 调用一个转发脚本（性能略低）。

`/etc/rsyslog.d/20-relog.conf`：

```ini
module(load="omprog")

template(name="relog_json" type="list" option.jsonftree="on") {
    constant(outname="source" value="rsyslog" format="jsonf")
    property(outname="host"  name="hostname" format="jsonf")
    property(outname="app"   name="$!relog_app" format="jsonf")
    property(outname="level" name="syslogseverity-text" format="jsonf")
    property(outname="msg"   name="msg" format="jsonf")
    property(outname="time"  name="timereported" dateFormat="rfc3339" format="jsonf")
}

if $programname == "" then {
    set $!relog_app = "syslog";
} else {
    set $!relog_app = $programname;
}

*.* action(type="omprog"
           binary="/usr/local/bin/relog-forward.sh"
           template="relog_json"
           confirmMessages="on")
```

`/usr/local/bin/relog-forward.sh`（`chmod 755`）：

```bash
#!/usr/bin/env bash
set -u
RELOG_URL="${RELOG_URL:-http://127.0.0.1:8080/api/logs}"
while IFS= read -r line; do
    [ -z "$line" ] && continue
    if curl -fsS -m 5 -o /dev/null -X POST "$RELOG_URL" \
        -H 'content-type: application/json' --data-binary "$line"; then
        echo "OK"
    else
        echo "FAIL"
    fi
done
```

> `confirmMessages="on"` 时会以脚本输出 `OK`/`FAIL` 判断投递结果，失败的消息会被 rsyslog 重试。

### 4.6 syslog 等级映射

`syslogseverity-text` 会被 ReLog 直接解析，对应关系如下（无需额外转换）：

| syslog | 数值 | ReLog `level` |
| --- | --- | --- |
| `emerg` | 0 | `fatal` |
| `alert` | 1 | `fatal` |
| `crit` | 2 | `fatal` |
| `err` | 3 | `error` |
| `warning` | 4 | `warn` |
| `notice` | 5 | `info` |
| `info` | 6 | `info` |
| `debug` | 7 | `debug` |

### 4.7 HTTPS

ReLog 在反向代理后面启用 TLS 时：

```ini
action(
    type="omhttp"
    server="relog.example.com"
    serverport="443"
    restpath="api/logs"
    httpcontenttype="application/json"
    template="relog_json"
    useHttps="on"
    tls.cacert="/etc/ssl/certs/ca-certificates.crt"   # 自签证书时换成自己的 CA
)
```

---

## 5. 验证链路

```bash
# 1) 服务是否在监听
curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8080/        # 期望 200

# 2) 手动写入一条日志
curl -i -X POST http://127.0.0.1:8080/api/logs \
  -H 'content-type: application/json' \
  -d '{"source":"manual","host":"web-01","app":"demo","level":"warn","msg":"hello"}'

# 3) 登录后查询（查询接口需要 Cookie）
curl -s -c /tmp/relog.jar -H 'content-type: application/json' \
  -d '{"username":"admin","password":"change-me"}' \
  http://127.0.0.1:8080/api/login
curl -s -b /tmp/relog.jar 'http://127.0.0.1:8080/api/count?app=demo'
```

rsyslog 侧：

```bash
sudo rsyslogd -N1                  # 只检查配置，无错误再重启
sudo systemctl restart rsyslog
logger -n 127.0.0.1 -P 514 -T -t demo "hello from rsyslog"
```

然后在面板「日志」页把 `app` 过滤为 `demo` 查看结果。

---

## 6. 排错

| 现象 | 可能原因 | 处理 |
| --- | --- | --- |
| ReLog 返回 `415` | 请求 `Content-Type` 不是 JSON | omhttp 设置 `httpcontenttype="application/json"` |
| ReLog 返回 `422` | 批量数组 / `level` 无法识别 / 字段类型错误 | 关闭 `batch`；确认 `level` 取值 |
| ReLog 返回 `400` | `app` 或 `msg` 为空 | 用 `programname` 兜底 `app`；确认模板字段名正确 |
| 登录后接口仍 `401` | Cookie 未保存 | 见 README「鉴权配置」；HTTP 下不能被标记 `Secure` |
| rsyslog 无报错但没数据 | 消息未进入转发规则 | 检查 `input(... ruleset=...)` 是否指向正确的 ruleset，或主规则集里的 `*.* action(...)` 是否存在 |
| rsyslog 反复重试 | ReLog 不可达或返回 5xx | 检查 `server`/`serverport`/`restPath` 与网络、防火墙；查 `journalctl -u rsyslog` |
| 容器日志没跟上 | 修改日志驱动后未重建容器 | `docker compose up -d --force-recreate` |

查看 rsyslog 自身日志：

```bash
journalctl -u rsyslog -f
```

---

## 7. 安全建议

- `POST /api/logs` 无鉴权，公网部署时请限制来源 IP（反向代理 `allow`/`deny` 或防火墙）。
- 生产环境启用 HTTPS：登录密码与日志内容都是敏感数据。
- 定期备份 `./data/relog.duckdb`；JWT 密钥存于其中，丢失后所有登录状态失效（重新登录即可）。
