# Therapon

> **Therapon**（θεράπων，希腊语“侍从、服务者”）——用 **Rust + GPUI Kit** 编写的原生 Windows 服务管理器，纯 Win32 服务控制管理器（SCM）API，不依赖 `services.msc` 或任何页面跳转。

![Therapon 图标](assets/icon-app.png)

## 功能

- **完整服务列表**：枚举本机全部 Win32 服务（含共享进程 / 独立进程服务），读取服务名、显示名称、描述、运行状态、启动类型（自动 / 自动（延迟启动）/ 手动 / 禁用 / 引导 / 系统）、登录身份、PID、二进制路径、错误控制。
- **快速定位**：按显示名称、服务名、描述、登录身份或可执行路径实时搜索（空格分隔多关键词）；快捷筛选标签：全部 / 正在运行 / 已停止 / 自动启动 / 已禁用；独立滚动条。
- **详情与依赖**：选中服务后展示完整描述、启动类型下拉、信息卡、依赖的服务与被依赖的服务（`EnumDependentServicesW`）。
- **原生管理操作**：
  - 启动 / 停止 / 暂停 / 继续 / 重启（`StartServiceW`、`ControlService`、`QueryServiceStatusEx` 等待终态）
  - 修改启动类型（`ChangeServiceConfigW` + 延迟启动标志 `ChangeServiceConfig2W`）
- **操作前预览确认**：所有写操作先弹出确认条；停止 / 重启会列出将受影响的依赖服务，修改启动类型会显示前后值，取消不产生任何修改。
- **安全提权**：以普通权限启动时可只读浏览；右上角“以管理员身份重启”通过 `ShellExecuteW("runas")` 提权后解锁修改；未提权时写操作会被拦截并提示。
- **反馈清晰**：成功 / 失败均有底部 Toast 提示（包含 Windows 错误原因），可随时点击“刷新”重新读取状态。
- **单文件便携**：`.cargo/config.toml` 开启 `+crt-static`，`therapon.exe` 不依赖 VC 运行库；图标通过 `include_bytes!` 内嵌，运行期不需要 `assets/` 或固定盘符。

## 界面结构

- 顶部：应用标题、服务搜索框、刷新按钮、管理员状态徽标 / “以管理员身份重启”
- 左侧：服务筛选标签 + 服务列表（状态色点、显示名称、服务名、启动类型、状态），独立滚动
- 右侧：服务详情卡（标题、描述、操作按钮、启动类型下拉）、信息卡、依赖关系卡片，整栏独立滚动
- 确认条与 Toast：危险或配置修改前先展示影响范围

## 构建与测试

要求：Windows 10 1809+ / Windows 11（x64），Rust stable（MSVC 工具链），Visual Studio Build Tools（含 Windows SDK）。

```powershell
# 开发构建
cargo build -p therapon

# 发布构建（静态 CRT，单文件）
cargo build --release -p therapon

# 测试（核心逻辑 + SCM 只读集成测试）
cargo test --workspace
```

也可以使用 `scripts\build.cmd`，它会优先加载常见的本机 E 盘工具链，换机器时自动回退到 PATH 中的 `cargo`。

## 工程结构

```
crates/
  core/     therapon-core     服务模型（状态 / 启动类型 / 筛选 / 依赖动作）与 ServiceBackend 接口（零 Win32 依赖）
  scm/      therapon-scm      Win32 SCM 原生实现（枚举、配置查询、描述/延迟标志、依赖、启停、启动类型修改）
  elevate/  therapon-elevate  TokenElevation 检测与 runas 重启
  ui/       therapon-ui       GPUI 界面（只依赖 core + elevate，不直接调用 Win32）
  app/      therapon          main：窗口组装；build.rs 嵌入 exe 图标
assets/                       应用图标（PNG / ICO）
scripts/                      构建脚本与图标生成脚本
```

数据流：`UI → Arc<dyn ServiceBackend> → ScmBackend → Win32 SCM`。核心筛选与状态逻辑不依赖系统，可用单元测试覆盖；SCM 实现通过只读集成测试验证。

## 使用的原生接口

`OpenSCManagerW`、`OpenServiceW`、`EnumServicesStatusExW`、`QueryServiceConfigW`、`QueryServiceConfig2W`（描述 / 延迟自动启动）、`QueryServiceStatusEx`、`EnumDependentServicesW`、`StartServiceW`、`ControlService`、`ChangeServiceConfigW`、`ChangeServiceConfig2W`、`CloseServiceHandle`。

## 技术栈与参考

- [GPUI Kit](https://gpui-kit.com) 1.1.0（GPUI / GPUI Component 控件、主题、Lucide 图标，Apache-2.0）
- [windows](https://crates.io/crates/windows) 0.62（windows-rs，MIT / Apache-2.0）
- [image](https://crates.io/crates/image) 0.25（PNG 图标解码，MIT / Apache-2.0）
- 交互与功能设计参考了开源项目：[windows-scm](https://crates.io/crates/windows-scm)（SCM 封装思路）、[win11-service-tui](https://docs.rs/crate/win11-service-tui/1.0.0)（Rust 服务列表/筛选/批量管理）、[Better Windows Services](https://betterwindowsservices.donislawdev.com/)（操作前预览影响范围、展示依赖）、WinUtil（服务配置管理）。

## 已知限制

- 列表为手动刷新（点击“刷新”或执行操作后重新读取），暂未加入定时轮询。
- 暂不支持新建/删除服务、登录身份/密码修改、失败恢复动作配置、批量操作。
- 启动/停止/启动类型写入需要管理员权限；本仓库测试仅做只读验证，未在测试中修改真实系统服务。

## 许可证

[MIT](LICENSE) © 2026 Escanor