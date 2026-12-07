# Nyan-Desk-Service

基于 **Rust + Tokio + Axum** 实现的高性能 **Nyan-Desk** 信令注册、NAT 类型探测、P2P UDP 打洞协调、加密 TCP 中继转发服务端，内置基于 **React + TypeScript + Material Design 3 (Material You)** 设计的单二进制管理控制台。

## 核心能力

- **设备注册与信令中心（TCP `19528`）**
  - 管理 9 位设备码在线状态与心跳保活，连接中继服务器强制要求普通成员账号登录，并支持运行期动态 ACL 封禁（按设备码 / 来源 IP）。
  - 收到主控端连接请求后，自动根据双方 NAT 类型（Cone vs Symmetric）决定直走 **P2P UDP 打洞** 还是 **TCP 中继转发**。
- **双端口 UDP STUN / Reflexive 地址探测（UDP `19528` + `19529`）**
  - 返回客户端公网映射 `IP:Port`，客户端通过同套接字探测双端口即可区分 Cone NAT（可打洞）与 Symmetric NAT（需中继）。
- **同步 P2P 打洞协调 + 无缝中继回退**
  - 同时向被控端与主控端下发 `PunchCoordinate`（公网 UDP 候选 + 局域网 UDP/TCP 候选 + 唯一 `session_token`），指导双方同步双向发包打通 NAT 洞口。
  - 若打洞超时或失败，主控端上报 `FallbackToRelay`，服务端立即通知双方通过同一 `session_token` 切换至中继端口。
- **高吞吐端到端加密 TCP 中继转发（TCP `19530`）**
  - 40 字节二进制握手配对（`NYRL` + 角色 + 32 字节 hex `session_token`），128 KB 全双工异步透传缓冲区，服务端完全不接触明文画面与键鼠数据（保留两端 ECDH-P256 + AES-256-GCM 端到端加密）。
  - 支持最大并发会话数、100ms 平滑子窗口单会话限速、空闲超时回收、实时双向流量追踪与管理员强制断开。
- **内置 Material Design 3 管理控制台 & REST / SSE API（HTTP `127.0.0.1:19531`）**
  - 通过 `rust-embed` 将 React + TypeScript 前端静态打包进单一可执行文件，零外部 CDN 依赖（支持纯内网环境）。
  - **Material You 动态主题**：4 套动态色板（海洋蓝 / 霓虹紫 / 翡翠青 / 珊瑚绯）× 浅色/深色模式一键切换。
  - **五大管理视图**：
    1. **运行总览**：在线设备、活跃中继容量、P2P 打洞成功率、实时转发速率、近 2 分钟交互式 SVG 遥测趋势图、NAT 分布与端口状态。
    2. **在线设备**：实时搜索与 NAT 筛选、设备码一键复制、强制踢下线、一键封禁设备码或 IP。
    3. **中继与配对**：活跃中继通道双向实时流量监控与强制断开、待配对房间状态监控。
    4. **安全与日志**：200 条结构化实时审计事件流（SSE 1.5s 推送）与 ACL 黑名单管理。
    5. **参数热配置**：无需重启服务端，在线热更新并发上限、单会话带宽限速、空闲超时、设备 TTL 与打洞超时。
  - **接口清单**：
    - `GET /`：Material Design 3 管理控制台（SPA）
    - `GET /health`、`GET /stats`：健康探针与 JSON 指标快照
    - `GET /api/admin/overview`、`GET /api/admin/stream`：全量状态与 SSE 实时推送
    - `GET /api/admin/peers`、`POST /api/admin/peers/{device_id}/kick`
    - `GET /api/admin/relays`、`POST /api/admin/relays/{token}/kick`
    - `POST /api/admin/acl/block`、`POST /api/admin/acl/unblock`
    - `GET /api/admin/config`、`PUT /api/admin/config`
    - `GET /api/admin/auth/status`、`POST /api/admin/auth/login`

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
| `npm run start` | 启动已编译的 `release` 单文件服务端（若尚未编译则自动先构建） |
| `npm test` | **全量测试**：前端 `tsc -b` 类型检查 + Rust 全量集成测试（`cargo test`） |
| `npm run test:rust` | 仅运行 Rust 集成测试 |
| `npm run check` / `npm run lint` | 前端 TypeScript 检查 + Rust `cargo clippy --all-targets -- -D warnings` |
| `npm run clean` | 清理 `web/dist` 与 Rust `target/` 构建产物 |

### 常用示例

```powershell
cd Nyan-Desk-Service

# 1. 首次安装依赖（若已安装则跳过）
npm run setup

# 2. 启动全栈开发模式（前端 http://localhost:5173 + 后端 http://127.0.0.1:19531）
npm run dev

# 3. 带参数透传启动开发模式（支持 --admin-username、--admin-password、--metrics-bind 等全部服务端参数）
npm run dev -- --admin-username "admin" --admin-password "dev-secret" --metrics-bind "127.0.0.1:19600"

# 4. 运行静态检查与全量集成测试
npm run check
npm test

# 5. 构建并运行生产级单文件服务
npm run build
npm run start -- --admin-username "admin" --admin-password "my-admin-password"
```
