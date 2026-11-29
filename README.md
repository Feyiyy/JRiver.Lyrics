# JRiver.Lyrics

适用于 **JRiver Media Center (64-bit)** 的轻量级沉浸式中文歌词面板、DirectComposition 桌面歌词与 Windows SMTC 系统媒体桥接插件。

## 核心特性

- **嵌入式面板 + 无边框独立沉浸窗**：
  - 通过轻量级纯 `IDispatch` 晚绑定 C# COM/ActiveX 宿主 (`JRiver.Lyrics.Plugin.dll`) 接入 JRiver **服务与插件** 导航栏，无需 `Interop.MediaCenter.dll` / `.tlb` 版本绑定即可适配各版本 64 位 JRiver Media Center，并内置 ROT (`Marshal.GetActiveObject`) 回退连接机制。
  - **无边框独立窗口**：去除原生白色标题栏，采用 Windows 11 DWM 原生圆角与阴影，支持窗体边缘 `5px` 八向拖拽缩放、顶栏空白处拖拽移动、双击最大化/还原、**窗口置顶 (`Pin`)**、最小化/最大化与 `F11` 全屏。
  - **单活渲染仲裁**：打开独立窗或最小化/隐藏面板时自动协调活跃 WebView2 实例，并对闲置实例触发 `TrySuspendAsync()` 进程级挂起，避免双窗口重复渲染与后台资源占用。
  - 界面基于 `@applemusic-like-lyrics/core` 构建，提供 WebGL 封面流体动态背景、物理弹簧错峰滚动、对唱左右对齐与和声小字。
- **仅保留 SMTC 系统广播模式**：
  - 可在设置面板「插件运行 -> 仅保留 SMTC 系统广播」或系统托盘右键菜单一键切换。
  - 开启后自动停用本地/在线搜词、桌面歌词窗口与前端动画渲染（降为 0 额外开销），仅向 Windows SMTC 及 BetterLyrics / Lyricify 等第三方工具实时广播曲目信息、封面与毫秒级时间轴。
- **三档性能模式**：
  - 设置面板提供 **省电流畅**（默认，30 帧节流并关闭离屏合成与远景模糊，降低集显与风扇负载）、**均衡**、**极致** 三档性能模式，支持独立开关动态背景、弹性滚动、远景虚化与当前句放大。
- **内置 Windows SMTC 桥接**：
  - 在原生 Rust 引擎内直连 WinRT `SystemMediaTransportControls`（不依赖独立外部进程或开启 HTTP MCWS 服务）。
  - 即使 JRiver 使用 **ASIO / WASAPI 独占输出**，也能向 Windows 系统、锁屏、音量控制浮窗及兼容 SMTC 的第三方歌词/工具实时同步歌曲元数据、内嵌封面、时间轴，并响应系统媒体按键（播放/暂停/停止/上一曲/下一曲/拖动进度）。
  - 可在设置面板随时开关「向系统同步播放状态 (SMTC)」。
- **本地优先 + 多源并发搜词 + 简繁转换**：
  - **本地优先**：自动识别音频同目录 `.ttml` / `.lrc` / `.txt` 与音频内嵌 `Lyrics` 标签（兼容 UTF-8 / UTF-16 / GBK），支持手动导入本地歌词。
  - **在线并发匹配**：集成 `lyrics-helper` 与原生解密引擎，并发检索 **AMLL 歌词库**（TTML 逐字/对唱/和声）、**网易云音乐**（`YRC` 逐字 + 翻译 + 音译）、**QQ 音乐**（`QRC` 逐字解密 + 翻译 + 罗马音）、**酷狗音乐**（`KRC` 逐字解密 + 翻译 + 音译）及 **LRCLIB**，支持优先匹配逐字卡拉OK版本。
  - **繁体自动转简体**：默认将港台繁体歌词与译文转为简体中文（可在设置中关闭），不影响罗马音/音译显示。
  - 支持 `译优先` / `音译` / `译+音` / `无译文` 等副歌切换，支持导出含/不含逐字时间轴的 `.lrc`、在线匹配自动保存至歌曲目录及写回音频内嵌标签。
- **DirectComposition GPU 桌面歌词**：
  - 基于 `DirectComposition + DXGI Flip-Model SwapChain` 的硬件透明合成浮窗，支持 `双行交替` / `居中双行` / `精简单行` 三种布局、`纯透` / `悬停显示` / `常驻磨砂` 三种背景底托、随封面主色及多种预设配色、字号调节与鼠标穿透锁定。

---

## 运行环境要求

- **操作系统**：Windows 10 / Windows 11（64 位；推荐 Windows 11 以获得原生 DWM 圆角与边框效果）
- **播放器**：**JRiver Media Center 64 位版本**（暂不支持 32 位版 JRiver）
- **运行时依赖**：**Microsoft Edge WebView2 Runtime**（Windows 11 通常自带；Windows 10 若缺失需从微软官网下载安装 Evergreen Runtime）
- **无需开发工具**：使用 GitHub Releases 发布包无需安装 Visual Studio、Rust、Node.js 或 Windows SDK

---

## 安装与使用说明

### 一、安装发布版（推荐）

1. 前往本仓库 [Releases](https://github.com/Feyiyy/JRiver.Lyrics/releases) 页面下载最新的 `JRiver.Lyrics-v0.5.0-win-x64.zip`。
2. **解压到固定目录**（例如 `D:\Tools\JRiver.Lyrics\`）。
   - **重要提示**：安装时会通过 64 位 `RegAsm.exe /codebase` 将插件 DLL 路径写入系统 COM 注册表，安装成功后**请勿删除或移动该解压目录**。
3. **完全退出 JRiver Media Center**（确保系统托盘中也无残留进程）。
4. 双击运行目录内的 **`install.bat`**（会自动弹出 UAC 请求管理员权限，完成文件解除锁定、64 位 COM 注册与 `HKLM\SOFTWARE\J. River\Media Center *\Plugins\Interface\JRiver.Lyrics` 注册表写入）。
5. 重新启动 JRiver Media Center：
   - **内嵌面板**：在左侧导航栏展开 **服务与插件** -> 点击 **JRiver.Lyrics**（推荐开启 JRiver 菜单 **视图 -> 分割视图** 常驻显示）。
   - **独立沉浸窗**：点击面板右上角 `⛶` 按钮，或双击系统托盘 **「词」** 图标 / 右键托盘选择打开独立窗。

### 二、界面操作与快捷键

- **顶栏功能按钮**：
  - **电源总开关**：一键暂停或恢复插件运行（同步暂停歌词匹配、桌面歌词、动态背景、播控同步与 SMTC 广播；也可在「⚙ 设置 -> 启用歌词插件功能」或右键系统托盘「启用歌词插件功能」切换）。
  - **搜词**：打开搜词抽屉，支持按曲名/歌手指定平台（AMLL / 网易云 / QQ音乐 / 酷狗 / LRCLIB）检索、强制重搜、导入本地 `.lrc` / `.ttml`，以及应用或保存 `.lrc`。
  - **译优先**：循环切换副歌（翻译 / 音译 / 双显 / 无译文）显示模式。
  - **桌面**：显示 / 隐藏桌面歌词浮窗（锁定鼠标穿透后，顶栏会出现 **解锁** 按钮）。
  - **⚙（设置）**：切换性能档位（省电流畅 / 均衡 / 极致）、动态背景与滚动动效、简繁转换、SMTC 同步、底部播控栏显示、桌面歌词布局/底托/配色/字号，以及保存 `.lrc` / 写入音频标签。
  - **⛶ / 窗口按钮**：切换独立弹窗或全屏；独立窗右上角支持 **Pin 置顶**、最小化、最大化/还原、关闭（关闭独立窗仅隐藏窗口，不退出插件与桌面歌词）。
- **播放与调轴交互**：
  - **点击任意歌词句**：跳转至该句对应时间点播放。
  - **`Shift + 鼠标滚轮`**：以 `±0.1s` 微调当前曲目时间偏移（也可使用底部 `-0.1s` / `0s` / `+0.1s`）。
  - **`F11` / `Esc`**：独立窗切换全屏 / 退出全屏。
- **全局热键**：
  - **`Ctrl + Alt + L`**：锁定 / 解锁桌面歌词鼠标穿透。
  - **`Ctrl + Alt + D`**：显示 / 隐藏桌面歌词。

### 三、卸载与升级

- **升级新版**：完全退出 JRiver Media Center -> 建议先运行旧目录 `uninstall.bat` -> 解压新版并运行 `install.bat` -> 重启 JRiver。
- **彻底卸载**：完全退出 JRiver Media Center -> 双击运行 **`uninstall.bat`**（管理员权限执行 64 位 `RegAsm /unregister` 并删除 JRiver 注册表插件项）。
- **配置与日志目录**：
  - 配置文件与歌词缓存：`%APPDATA%\JRiver.Lyrics\config.json`（及同目录缓存文件）
  - 插件运行日志：`%APPDATA%\JRiver.Lyrics\plugin.log`（排查加载或连接异常时可查看该文件）

---

## 从源码编译（开发者）

- **构建工具依赖**：
  - Rust 工具链（`x86_64-pc-windows-gnullvm` + `llvm-mingw` 或适用 Windows x64 工具链；`core\.cargo\config.toml` 已配置 `target-feature=+crt-static` 以避免分发包动态依赖 `libunwind.dll`）
  - Node.js / npm
  - .NET Framework 4.x（Windows 自带 `C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe`，无需 Visual Studio 或 `TlbImp.exe`）
- **构建与安装命令**：
  ```powershell
  # 1. 关闭 JRiver Media Center 后编译全量产物到 dist\
  .\build.ps1

  # 2. 注册安装（如已编译过，可加 -NoBuild 跳过编译）
  .\install.ps1 -NoBuild
  ```
  *(注：从源码仓库直接双击 `install.bat` 时，因同目录存在 `build.ps1`，脚本会先自动执行一次 `.\build.ps1`。)*

---

## 项目声明与免责声明

1. **非官方身份与商标声明**：本项目为独立第三方开源插件，与 **JRiver, Inc.**、**Apple Inc.** 及文中所提及的任何音乐平台均无官方合作、授权或从属关系；相关软件名称与商标均归各自权利人所有。
2. **歌词与版权声明**：
   - 本插件本身**不内置、不存储、不分发**任何受版权保护的音频、专辑封面或歌词库数据。
   - 本地文件读取与在线检索功能仅根据用户当前播放曲目，在用户本地设备按需读取本地标签/文件或请求第三方公开接口，所获歌词与封面内容的版权归原词曲作者、版权方及对应平台所有。
   - 请仅在个人学习、研究及符合当地法律法规和平台服务条款的范围内使用本插件，切勿用于任何商业分发或侵权用途。
3. **系统修改与数据安全提示**：
   - 安装与卸载脚本需要管理员权限以注册 64 位 `.NET` COM 组件和写入 `HKLM\SOFTWARE\J. River\...` 插件注册表项，源码完全公开可供审计。
   - 使用「写入音频文件内嵌标签」功能前，建议对重要音频文件做好备份。
4. **按现状提供（AS IS）**：本软件按「现状」开源提供，不附带任何明示或暗示的适用性或稳定性担保；使用本插件产生的一切风险由使用者自行承担。

---

## 开源协议

本项目基于 **GNU Affero General Public License v3.0 (`AGPL-3.0`)** 协议开源（完整协议文本见 [LICENSE](LICENSE)）。因前端直接集成了同样采用 `AGPL-3.0-only` 授权的 `@applemusic-like-lyrics/core`，本项目整体遵循 `AGPL-3.0` 发布；任何基于本项目的修改或再分发也需遵守对应开源条款。

## 引用与致谢 (Credits & Acknowledgements)

本项目的实现离不开以下优秀的开源项目与工具库：

- **[applemusic-like-lyrics (`@applemusic-like-lyrics/core`)](https://github.com/amll-dev/applemusic-like-lyrics)** (`AGPL-3.0-only`) — 提供了基于物理弹簧滚动的 DOM 歌词播放器、逐字遮罩辉光动画与 WebGL 流体封面渲染器。
- **[amll-ttml-db](https://github.com/amll-dev/amll-ttml-db)** — 社区维护的高质量 TTML 逐字/对唱/和声歌词数据库。
- **[ChouChiu/Lyrics-Helper](https://github.com/ChouChiu/Lyrics-Helper)** — Rust 编写的多平台歌词搜索引擎、QRC/KRC/YRC/TTML 解析/解密库及 `ferrous-opencc` 简繁转换支持。
- **[WXRIW/Lyricify-Lyrics-Helper](https://github.com/WXRIW/Lyricify-Lyrics-Helper)** — `Lyrics-Helper` 的上游参考实现与多平台搜词/解密方案灵感来源。
- **[JRiverSmtcBridge](https://github.com/Feyiyy/JRiverSmtcBridge)** — 提供了通过 WinRT `ISystemMediaTransportControlsInterop` 为 JRiver Media Center 构建 Windows SMTC 桥接与封面同步的核心架构参考。
- **[windows-rs](https://github.com/microsoft/windows-rs)** — 提供 Rust 侧 Win32 / DirectComposition / DXGI / WinRT SMTC 系统接口绑定。
- **Microsoft Edge WebView2 SDK** & **esbuild** — 提供轻量 Web 渲染容器与前端极速打包。
