# AGENTS.md

## 项目概况

ReLog 是基于 Rust、Axum 和 DuckDB 的日志收集与查询面板。前端位于 `template/`，使用 Vue 3、TypeScript、Vite、Pinia 和 Tailwind CSS；前端构建产物由 `build.rs` 使用 `memory-serve` 嵌入 Rust 二进制。

开始改动前先阅读与任务相关的 `README.md` 和 `CONFIGURATION.md`。遵循现有实现与命名风格，优先做小范围修改；不要顺手重构无关代码。

## 目录职责

- `src/`: Rust 服务端。`router.rs` 定义路由，`handler.rs` 处理 HTTP 请求，`auth.rs` 负责鉴权，`database.rs` 与 `sql.rs` 管理 DuckDB 查询，`model/` 定义 API 与日志数据结构。
- `src/test.rs`: Rust 测试代码目前集中于此；新增测试时沿用现有测试组织方式。
- `template/src/`: Vue 前端，按现有 `views/`、`components/`、`stores/`、`models/`、`router/` 和 `style/` 的职责放置代码。
- `build.rs`: 嵌入 `template/dist`。Windows 下也使用嵌入式前端资源，不要改为依赖运行时目录加载。
- `data/`: 本地 DuckDB 数据与 WAL 文件。开发时不要删除、覆盖或提交这些运行数据。

## 常用命令

在仓库根目录运行后端命令：

```powershell
cargo fmt --check
cargo check
cargo test
```

前端命令在 `template/` 目录运行；依赖使用 pnpm，安装时保持锁文件一致：

```powershell
pnpm install --frozen-lockfile
pnpm type-check
pnpm build
pnpm format
```

`pnpm build` 会执行类型检查与 Vite 构建。Docker 镜像构建由根目录 `Dockerfile` 执行，包含前端构建与 Rust release 构建。

按改动范围选择验证：后端改动至少运行 `cargo check`，涉及行为时运行相关测试或 `cargo test`；前端改动运行 `pnpm type-check`，影响打包时再运行 `pnpm build`。不要为无关问题扩展改动范围。

## 行为与边界约定

- `POST /api/logs` 是公开的日志写入端点，供采集器调用；查询与统计接口受登录鉴权保护。变更路由或中间件时保持此边界，并检查未知 `/api` 路径仍返回 404。
- API 请求与响应遵循 `src/model/` 中的数据类型和 README 文档。前后端同时修改时保持字段名、分页、筛选和统计语义一致。
- 数据库默认位于 `./data/relog.duckdb`。查询条件应使用参数绑定，避免将外部输入拼入 SQL；遵循现有 SQL 常量与数据库错误映射方式。
- 用户名、密码和 JWT 密钥通过环境变量或数据库配置提供。不要在源码、测试输出或文档示例中加入真实凭据；示例使用明显的占位值。
- 登录 Cookie 的 Secure 行为受 HTTPS、代理头和 `RELOG_COOKIE_SECURE` 配置影响。改动鉴权时同步检查相关文档和代理场景。
- 不要提交 `target/`、`template/node_modules/`、`template/dist/`、本地数据库/WAL、构建缓存或密钥。除非任务明确要求，不修改依赖版本或锁文件。

## 前端约定

- 沿用 Vue 3 Composition API、TypeScript 和现有组件/样式体系；不要引入新的 UI 或状态管理依赖来替代已有方案。
- 优先复用现有组件、模型、Pinia store 与 API 调用方式。界面文案保持简洁，并确保加载、空结果和失败状态与数据展示逻辑相符。
- 调整 API 参数或数据结构时，同时核对对应 Rust handler/model 与前端调用方。

## 文档维护

当 API、环境变量、部署方式、数据格式或开发命令发生变化时，更新对应的 `README.md` 或 `CONFIGURATION.md`。保持示例与实际实现一致。
