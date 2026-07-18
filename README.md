# Token Monitor Windows

Windows 10/11 毛玻璃中转用量监控器，基于 MIT 许可的
[Joyi-code/DeepSeekMonitorWindows](https://github.com/Joyi-code/DeepSeekMonitorWindows)
改造。保留其 Tauri + React + CSS 视觉、托盘和单实例能力，数据层替换为 One API / New API 中转账户。

## 功能

- 多中转账户管理与主页切换。
- `/api/user/self` 余额查询。
- `/api/log/self` 分页日志、模型 Token、请求数、缓存命中、费用和 7 天趋势。
- OpenAI Admin Usage/Costs API 可选回退。
- Windows DPAPI `CurrentUser` 加密访问令牌和 Admin Key。
- 自动刷新、开机自启、托盘显示/隐藏、亮暗毛玻璃主题。
- NSIS 安装包创建桌面快捷方式和开始菜单入口。

## 配置

配置保存在：

```text
%LOCALAPPDATA%\TokenMonitor\settings.json
```

中转名称、地址和用户 ID 为普通配置；访问令牌和 Admin Key 使用 Windows DPAPI 加密。
旧 WinForms 配置不兼容时会自动使用空配置，请重新填写。

## 开发与构建

要求 Node.js 18+、Rust MSVC 和 Visual Studio Build Tools（Desktop development with C++）。

```powershell
npm install
powershell -ExecutionPolicy Bypass -File scripts\tauri-build.ps1
```

产物：

```text
src-tauri\target\release\token-monitor.exe
src-tauri\target\release\bundle\nsis\TokenMonitor_3.0.0_x64-setup.exe
```

## 许可证与来源

本项目保留上游 `LICENSE`，采用 MIT License。界面与 Tauri 框架来源于 DeepSeekMonitorWindows，Token Monitor 的中转数据层、多账户、DPAPI 和图标为后续改造。
