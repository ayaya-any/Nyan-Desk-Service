# Nyan-Desk-Service

基于 **Rust + Tokio + Axum + SQLite** 实现的高性能 **Nyan-Desk** 信令注册、NAT 类型探测、P2P UDP 打洞协调、加密 TCP 中继转发服务端，内置基于 **React + TypeScript + Material Design 3 (Material You)** 设计的单二进制管理控制台。

## 核心能力

- **设备注册与信令中心（TCP `19528`，支持 TLS 1.3）**
  - 管理 9 位设备码在线状态与心跳保活，连接中继服务器强制要求普通成员账号登录，并支持运行期动态 ACL 封禁（按设备码 / 来源 IP）。
  - 同设备码重连上线时自动踢除被替代的旧连接，心跳端口轮换时自动清理过期 UPnP/IPv6 映射，并对双栈监听下的 IPv4-mapped IPv6 地址自动规范化。
- **3 端口 UDP STUN / Reflexive 地址探测（UDP `19528` + `19529` + 可选 `19532` 与备选 IP）**
  - 返回规范化公网映射 `IP:Port`，客户端通过同套接字顺序探测多端口即可精确区分 Cone NAT、线性步长 Symmetric NAT（`PortPredict`）与随机端口 Symmetric NAT（`BirthdaySpray`）。
- **智能多策略 P2P 打洞计划 + 并行中继秒连与无感热升级**
  - 结合双方 NAT 画像、Global IPv6 能力与 UPnP/NAT-PMP 映射下发 `NatPunchPlan`（`Direct` / `Ipv6First` / `PortPredict` / `BirthdaySpray` / `TcpSimultaneous`）并实时转发 `FreshCandidates` Trickle 候选（同时兼容旧版 `PunchCoordinate`）。
  - 支持 `parallel_relay_ready` 并行中继模式：优先 150 ms 级建立加密中继并在后台同步打洞，快速打洞成功时保留中继房间直至 `"NYUP"` 热升级完成，防止中继配对提前失效。
- **高吞吐端到端加密 TCP 中继转发（TCP `19530`）**
  - 40 字节二进制握手配对（`NYRL` + 角色 + 32 字节 hex `session_token`），128 KB 全双工异步透传缓冲区，服务端完全不接触明文画面与键鼠数据（保留两端 ECDH-P256 + AES-256-GCM 端到端加密）。
  - 支持最大并发会话数、1 MB TCP 套接字缓冲区全速直通转发、空闲超时回收、实时双向流量追踪与管理员强制断开。
- **TOML 配置文件管理（`config.toml`）**
  - 首次启动自动在当前目录生成带完整中文注释的 `config.toml`（分段结构 `[server]`、`[database]`、`[auth]`、`[tls]`、`[relay]`、`[logging]`，同时兼容旧版平铺格式），后续启动自动加载同目录或可执行文件目录的 `config.toml`。
  - 支持通过 `--config <路径>` / `NYAN_CONFIG` 指定配置文件，通过 `--init-config` 单独生成模板；CLI 参数与环境变量优先级高于配置文件。
  - 在 Web 管理后台修改「参数热配置」后，立即热生效并保留原注释自动写回 `config.toml`。
- **内嵌 SQLite 3 (WAL) 数据库持久化（`nyan-desk.db`）**
  - 通过 `rusqlite (bundled)` 静态内嵌 SQLite 3，保持单二进制零外部 DLL 依赖，启用 WAL 模式与外键约束。
  - 完整持久化 **管理员/普通成员账号**、**Web 与客户端登录会话（服务重启免重新登录）**、**ACL 安全封禁名单** 与 **结构化审计日志**。
  - 检测到历史 `nyan-accounts.json` 且数据库尚无账号时，启动自动无感迁移导入 SQLite。
- **内置 Material Design 3 管理控制台 & 独立登录页面（HTTP/HTTPS `127.0.0.1:19531`）**
  - 通过 `rust-embed` 将 React + TypeScript 前端静态打包进单一可执行文件，零外部 CDN 依赖（支持纯内网环境）。
  - **独立全屏登录与初始化页面（`/login`、`/setup`）**：未登录或首次初始化管理员时直接呈现独立分屏 Material 3 认证页面（支持密码显示切换、动态主题色/明暗切换与登录后自动跳回目标页）。
  - **双角色工作台（管理员 / 普通成员）**：管理员管理全局设备、中继、普通成员账号、安全 ACL 与参数热配置；普通成员进入个人工作台管理名下在线设备、中继与个人资料。
  - **接口清单**：
    - `GET /`、`GET /login`、`GET /setup`：Material Design 3 管理控制台（SPA）
    - `GET /health`、`GET /stats`：健康探针与 JSON 指标快照
    - `GET /api/admin/auth/status`、`POST /api/admin/auth/setup`、`POST /api/admin/auth/login`、`POST /api/admin/auth/logout`、`GET/PUT /api/admin/auth/me`
    - `GET /api/admin/overview`、`GET /api/admin/stream`：全量状态与 SSE 实时推送
    - `GET /api/admin/peers`、`POST /api/admin/peers/{device_id}/kick`
    - `GET /api/admin/relays`、`POST /api/admin/relays/{token}/kick`
    - `GET/POST /api/admin/accounts`、`PUT/DELETE /api/admin/accounts/{id}`
    - `POST /api/admin/acl/block`、`POST /api/admin/acl/unblock`
    - `GET /api/admin/config`、`PUT /api/admin/config`

## 配置文件示例

参考项目根目录的 [config.example.toml](config.example.toml)，也可执行：

```powershell
# 生成默认带注释的 config.toml
.\target\release\nyan-desk-service.exe --init-config

# 指定配置文件与 SQLite 数据库路径启动
.\target\release\nyan-desk-service.exe --config .\config.toml --database .\nyan-desk.db
```

## 快速开始（统一使用 npm 命令）

在 `Nyan-Desk-Service/` 目录下即可通过统一 `npm run` 命令完成开发、构建、测试与启动：

| 命令 | 作用 |
| --- | --- |
| `npm run setup` | 安装前端 `web/` 依赖（首次克隆执行；运行 `npm install` 也会自动触发） |
| `npm run dev` | **一键全栈开发**：同时启动 Rust 后端（监听 `src/` 变动自动编译重启）+ React Vite HMR（`http://localhost:5173`，自动代理 `/api` 与 SSE） |
| `npm run dev:server` | 仅启动 Rust 开发服务端（监听 `src/` 自动重编重启） |
| `npm run dev:web` | 仅启动 React Vite 热重载前端 |
| `npm run build` | **全量生产构建**：先编译前端 `web/dist`，再打包嵌入式单文件二进制 `target/release/nyan-desk-service.exe` |
| `npm run build:web` | 仅执行前端 TypeScript 检查与 Vite 生产打包 |
| `npm run build:server` | 仅构建 Rust `release` 服务端二进制 |
| `npm run build:debug` | 构建前端与 Rust `debug` 服务端 |
| `npm run start` | 启动已编译的 `release` 单文件服务端（首次自动生成 `config.toml` 与 `nyan-desk.db`） |
| `npm test` | **全量测试**：前端 `tsc -b` 类型检查 + Rust 集成测试 |
| `npm run test:rust` | 仅运行 Rust 集成测试 |
| `npm run check` / `npm run lint` | 前端 TypeScript 检查 + Rust `cargo clippy` 静态检查 |
| `npm run clean` | 清理 `web/dist` 与 Rust `target/` 构建产物 |

### 常用示例

```powershell
cd Nyan-Desk-Service

# 1. 首次安装依赖（若已安装则跳过）
npm run setup

# 2. 启动全栈开发模式（首次自动生成 config.toml 与 nyan-desk.db）
npm run dev

# 3. 使用自定义配置文件与参数覆盖启动
npm run start -- --config ./config.toml --database ./data/nyan-desk.db --metrics-bind "127.0.0.1:19531"

# 4. 构建生产级单文件服务
npm run build
```

## 自动发布（GitHub Actions）

项目已配置 [.github/workflows/release.yml](.github/workflows/release.yml)，推送形如 `v*` 的 Git Tag（如 `v0.2.2`）时会自动构建内嵌 M3 前端的跨平台单文件发布包并发布至 GitHub Releases：

- `linux-x86_64`（`.tar.gz`）
- `linux-aarch64`（`.tar.gz`）
- `windows-x86_64`（`.zip`）
- `macos-arm64`（`.tar.gz`）
- `SHA256SUMS.txt`

```powershell
git tag -a v0.2.2 -m "Release v0.2.2"
git push origin master v0.2.2
```
