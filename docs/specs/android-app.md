# KeyTree Android 版设计与实现规格

> 版本：v0.1（MVP 规格草案）
> 状态：待确认
> 适用范围：基于现有 KeyTree（Tauri 2 + Vue 3）适配 Android 客户端，同时保持 Windows 桌面端零回归。

---

## 1. 目标与边界

### 1.1 核心目标
- **一套代码双端维护**：复用现有 Vue 3 前端、KDBX 4 读写、搜索、TOTP、WebDAV 三方合并与本地备份核心逻辑，通过 Tauri 2 构建可安装的 Android APK。
- **与 Windows 版完全互通**：同一个 `.kdbx` 密码库（含密钥文件、TOTP、自定义字段、历史记录、公开提示）可在电脑和手机之间通过 WebDAV（如坚果云）安全同步。
- **原生移动端安全与体验**：具备手机端响应式界面、生物识别（指纹/面容/设备锁屏）快速解锁、防截屏、安全剪贴板和后台自动锁定。
- **云端自动打包**：通过 GitHub Actions 自动编译并产出 APK，本机无需安装 JDK / Android SDK / NDK。

### 1.2 第一版（MVP）功能范围
1. **密码库基础管理**
   - 新建本地密码库、从手机本地导入 `.kdbx`（SAF）、**从 WebDAV 直接拉取密码库**、导出加密 `.kdbx` 副本。
   - 分组筛选、账号视图、关键词搜索、收藏、回收站、条目详情与历史版本、新增/编辑/删除条目。
   - 随机密码/口令短语生成、TOTP 动态验证码实时倒计时与一键复制。
   - 支持主密码 + 密钥文件解锁。
2. **WebDAV 同步**
   - 连接测试、手动同步（拉取 → 三方合并 → 保存本地 → 条件上传）、锁定时自动同步。
   - 完全复用桌面端坚果云 ETag 兼容与防覆盖机制。
3. **手机安全保护**
   - **生物识别快速解锁**：Android Keystore + `BiometricPrompt`（指纹 / 面容 / 设备凭据），支持高安全模式一键清空。
   - **安全剪贴板**：Android 13+ 附加 `EXTRA_IS_SENSITIVE` 隐私遮罩（系统弹窗不显示明文密码）+ 定时自动清空。
   - **防截屏**：`WindowManager.LayoutParams.FLAG_SECURE`，阻止截屏录屏并在多任务切换视图隐藏画面。
   - **后台/锁屏自动锁定**：监听 Android Activity 进入后台（`onStop`），先保存未落盘改动，再按设定时间（立即 / 30 秒 / 1 分钟 / 跟随空闲）自动锁定。
4. **移动端界面与交互**
   - 手机竖屏单栈导航（列表 ↔ 详情）、侧滑抽屉（分组/账号）、悬浮新建按钮、安全区（刘海/导航条）适配、系统返回键支持。
   - 自动隐藏桌面专属能力（全局快捷键、开机自启、快速面板、剪贴板自动识别）。
5. **自动化构建**
   - GitHub Actions 工作流（`.github/workflows/android-build.yml`），产出可直接安装的 `arm64-v8a` APK。

### 1.3 明确非目标（本期不做）
- Android 系统级自动填充服务（Autofill Service，涉及独立原生服务进程与单独 KDBX 解密栈，留待后续独立迭代）。
- 桌面快速面板（`panel` 窗口）、Auto-Type 模拟按键、全局快捷键、后台文件 watcher。
- Google Play / 应用商店上架配置。

---

## 2. 核心架构设计

### 2.1 平台隔离与 Rust 后端改造

当前仓库中 [Cargo.toml](file:///D:/workbuddy/Easy/keytree/src-tauri/Cargo.toml) 与 [lib.rs](file:///D:/workbuddy/Easy/keytree/src-tauri/src/lib.rs) 存在多处 Windows 强耦合，改造策略如下：

| 模块 | 当前现状（Windows 耦合） | 跨平台改造方案 |
| :--- | :--- | :--- |
| Cargo 依赖 | `windows`、`windows-sys`、`enigo`、`notify*`、`tauri-plugin-autostart`、`tauri-plugin-global-shortcut`、`tray-icon` 无条件编译 | 全部迁至 `[target.'cfg(not(any(target_os = "android", target_os = "ios")))'.dependencies]` 或 `cfg(windows)`；`tauri` 基础依赖仅保留跨平台 features |
| 窗口与权限 | `tauri.conf.json` 定义了 `main` + `panel` 窗口；`capabilities/default.json` 包含 `autostart:default` | 新增 `tauri.android.conf.json` 覆盖窗口为仅 `main`；拆分桌面与移动端 `capabilities` 权限配置 |
| WebDAV 随机数与加密 | `webdav.rs` 中 `make_token()` 用 `BCryptGenRandom`，`protect_profile()` 用 DPAPI，非 Windows 直接返回 `WD_UNSUPPORTED` | `make_token()` 改用跨平台 `getrandom`；`protect_profile()` / `unprotect_profile()` 抽象为平台凭据保护层（Windows 走 DPAPI，Android 走 Android Keystore AES-256-GCM） |
| 外部链接打开 | `open_url` 非 Windows 分支调用 `xdg-open`（Android 不存在） | Android 端使用 `tauri-plugin-opener` / Android Intent 唤起默认浏览器 |
| KDF（Argon2）性能 | 仅前端 `argon2-browser` WASM，手机 WebView 上 64~256 MiB 内存派生较慢甚至 OOM | 新增 Rust 原生 `argon2_hash` 命令（基于 `argon2` crate，支持 Argon2d / Argon2id / Argon2i），Android 优先走原生多线程/低开销计算，彻底避免 WebView WASM 内存瓶颈 |

### 2.2 自研内部 Tauri 2 Android 插件（`tauri-plugin-keytree-android`）

在 `keytree/src-tauri/plugins/tauri-plugin-keytree-android/` 下创建仓库内本地 Tauri 2 插件，由 Rust 声明命令接口、Kotlin 实现 Android 原生能力：

- **为什么用本地插件而不是把整个 `gen/android` 提交进 Git？**
  - CI 中运行 `tauri android init --ci` 可自动生成干净的 Android 工程并挂载本地插件的 Kotlin 源码与 Gradle 依赖，避免仓库充斥大量生成文件，且升级 Tauri 版本零冲突。

插件提供 6 项原生能力：
1. **Keystore 存储加密**（`keystoreEncrypt` / `keystoreDecrypt`）
   - 使用 AndroidKeyStore 生成并保存 AES-256-GCM 密钥（别名 `keytree_storage_key`），用于加密 WebDAV 配置文件及应用密码，无需每次弹生物识别。
2. **生物识别快速解锁**（`biometricStatus` / `biometricSave` / `biometricLoad` / `biometricClear`）
   - 使用 `androidx.biometric:biometric`（`BiometricPrompt`）配合 AndroidKeyStore 保护快速解锁凭据（支持 `BIOMETRIC_STRONG | DEVICE_CREDENTIAL`）。
   - 验证取消或系统生物识别变更导致密钥失效时，自动回落到主密码解锁并提示重新开启。
   - 高安全模式开启或手动“清除本机解锁缓存”时，彻底删除本地密文与 Keystore 密钥。
3. **安全剪贴板**（`copySecret` / `clearSecretClipboard`）
   - 写入 `ClipboardManager`，在 Android 13+（API 33+）为 `ClipDescription` 设置 `ClipDescription.EXTRA_IS_SENSITIVE = true`。
   - 启动定时任务在指定秒数后清空剪贴板（API 28+ 调用 `clearPrimaryClip()`，低版本写入空文本）；仅清理本应用写入的内容。
4. **防截屏开关**（`setScreenshotProtection(enable)`）
   - 在 UI 线程设置/清除 Activity Window 的 `WindowManager.LayoutParams.FLAG_SECURE`，同时防护截屏、录屏及最近任务缩略图预览。
5. **后台/锁屏生命周期事件**（`keytree:android-background` / `keytree:system-lock`）
   - Activity `onStop()` 时立即通知前端：先触发未保存修改落盘（`flushSave`），再按用户设置的“后台锁定延迟”执行锁定与剪贴板清理；`onStart()` 回到前台时检查经过时间决定是否立即锁库。
6. **SAF 文件导入与导出**（`pickImportFile` / `exportFile`）
   - 通过 `ActivityResultContracts.OpenDocument` 读取用户选中的 `.kdbx` 或密钥文件字节流；通过 `ActivityResultContracts.CreateDocument` 将加密 `.kdbx` 副本写出到用户指定位置。

### 2.3 Android 文件托管模型（解决 Scoped Storage）

Android 10+ 的系统文件选择器返回的是 `content://` URI，无法直接使用 `std::fs` 做原子 `tmp + fsync + rename`、`.bak` 滚动备份和同目录 `.keytree-backups` 快照。

因此 Android 端采用**应用私有托管 + SAF 导入导出**模型：
- **活跃库路径**：统一存放在应用私有目录 `app_data_dir()/vaults/<sanitized-name>.kdbx`。
  - 优点：真实 POSIX 文件路径，现有 `read_vault`、`write_vault`（临时文件 + fsync + 原子替换）、`stat_vault`、`.bak` 滚动备份、`.keytree-backups` 多版本快照及 `webdav.rs` 的路径规范化全部无缝复用。
- **三种获取密码库方式**（在移动端解锁页提供清晰入口）：
  1. **从 WebDAV 拉取**（推荐，与电脑版无缝衔接）：输入 WebDAV 文件 URL、用户名、应用密码 → 验证远端 `.kdbx` 签名并下载到私有 `vaults/` → 自动保存该库的 WebDAV 配置 → 输入主密码解锁。
  2. **导入手机文件**：通过 SAF 选择手机里的 `.kdbx` → 校验 KDBX 文件头 → 复制到私有 `vaults/` 目录并加入最近库列表。
  3. **新建密码库**：输入库名与主密码，直接创建于私有 `vaults/` 目录。
- **导出与备份提醒**：
  - 随时可通过“设置 → 数据 → 另存 KDBX 副本”经 SAF 导出到手机下载目录。
  - 在数据设置页明确提示：私有目录数据随应用卸载清除，请保持 WebDAV 同步或定期导出备份。

### 2.4 前端平台抽象与移动端响应式交互

- **平台能力层**：新增 `keytree/src/lib/platform.ts`，统一识别 `isAndroid`、`isDesktop` 与平台文案（如生物识别名称“生物识别解锁” vs “Windows Hello”）。
- **主界面 `MainView.vue`**：
  - 桌面端（`>= 768px`）：保持现有三栏布局（`200px / 1fr / 340px`）与全部快捷键完全不变。
  - 移动端（`< 768px`）：
    - **列表态**：精简顶栏（抽屉菜单按钮、库名切换、WebDAV 同步状态按钮、设置、锁定）+ 独立搜索框 + 全宽条目列表 + 右下角悬浮 `+` 新建按钮。
    - **详情态**：选中条目后切换为全屏详情视图，顶部提供返回栏、收藏与编辑入口。
    - **侧滑抽屉**：点击左上角菜单滑出 `GroupTree` / `UsernameList`（带遮罩层点击关闭）。
- **弹窗与抽屉适配**：
  - `UnlockView.vue`：移除 `max-height: 640px` 隐藏快速解锁按钮的规则，避免软键盘弹起遮挡/隐藏生物识别按钮；支持竖屏滚动与安全区留白。
  - `EntryDrawer.vue`、`SettingsModal.vue`、`BulkEntryDialog.vue`：小屏自动切换全屏布局，底部留足 `env(safe-area-inset-bottom)` 间距。
  - `SettingsModal.vue`：Android 端隐藏桌面专属设置（全局快捷键、开机启动、剪贴板自动识别）；在安全/便利页增加“切后台自动锁定”选项（立即 / 30 秒 / 1 分钟 / 5 分钟 / 关闭，默认 30 秒）。
  - **系统返回键**：监听返回事件，依次关闭弹层 → 关闭侧边抽屉 → 详情页返回列表页。

### 2.5 GitHub Actions 云端自动构建

新增 `.github/workflows/android-build.yml`：
- **触发方式**：支持 GitHub 页面手动触发（`workflow_dispatch`），以及推送 `android-v*` 或 `v*` tag 自动构建。
- **构建环境**：`ubuntu-latest` + Node 22 + Rust stable（`aarch64-linux-android`）+ JDK 17 + Android SDK/NDK（通过官方/社区成熟 action 安装并缓存 Cargo / Gradle / npm）。
- **构建步骤**：
  1. `npm ci && npm run build && npm test`
  2. `cargo test --manifest-path src-tauri/Cargo.toml`（非 Windows 平台单测）
  3. `npx tauri android init --ci`
  4. `npx tauri android build --apk --target aarch64`（主流现代安卓机均为 `arm64-v8a`，单架构打包更快、体积更小；如需通用包可在工作流输入参数勾选 universal）。
- **APK 签名策略**：
  - **已配置 GitHub Secrets**（`ANDROID_KEYSTORE_BASE64`、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`）：自动使用固定正式密钥签名并 `zipalign` / `apksigner`，**支持后续新版本直接覆盖安装且不丢失本地密码库**。
  - **未配置 Secrets（开箱即用兜底）**：自动生成临时签名证书签出可安装 APK 并上传到 Actions Artifacts（在输出日志提示配置固定 keystore 的方式，以免下次构建重装需卸载旧版）。

---

## 3. 异常场景与安全边界

1. **WebDAV 同步冲突与弱网中断**：沿用现有条件上传（`If-Match`）与乐观锁机制，网络中断或远端已被电脑端修改时安全中止，提示重新拉取合并，绝不盲目覆盖远端或本地文件。
2. **生物识别失效或系统重置**：用户增删手机指纹导致 Android Keystore 密钥失效时，捕获异常并自动清除失效缓存、提示用主密码解锁一次重新绑定，不卡死在解锁页。
3. **切后台被系统回收进程**：切后台先 `flushSave()`，落盘严格走 `tmp + fsync + rename`，进程被杀也不会留下半截损坏的 `.kdbx`。
4. **剪贴板后台限制**：Android 10+ 系统限制后台应用访问剪贴板；KeyTree 会在 Android 13+ 开启系统敏感遮罩，并在前台定时或切后台时尽力清空，同时在设置中如实说明系统限制。
5. **高安全模式一致性**：开启高安全模式会同时关闭生物识别快速解锁、清空本地缓存与 Keystore 凭据，行为与桌面端完全一致。

---

## 4. 验收标准（Definition of Done）

### 4.1 自动化验证（交付前必须全部通过）
1. **前端构建与类型检查**：`cd keytree && npm run build` 通过（0 TypeScript 错误）。
2. **前端回归测试**：`cd keytree && npm test` 全量通过（含移动端平台抽象及新增逻辑单测）。
3. **Rust 测试**：`cd keytree && cargo test --manifest-path src-tauri/Cargo.toml` 全量通过（Windows 端现有测试不回归 + 跨平台模块单测通过）。
4. **移动端视口验证**：在 390×844 移动端视口下核对解锁页、主列表、分组抽屉、条目详情、新建/编辑、WebDAV 配置与设置页布局无溢出、交互正常。
5. **Android 云端构建验证**：GitHub Actions `android-build.yml` 成功运行并产出可下载安装的 `.apk`。

### 4.2 手机真机验收清单（安装 APK 后）
- [ ] 安装与启动正常，界面适配手机屏幕且无桌面冗余元素。
- [ ] 可通过“从 WebDAV 拉取”直接下载电脑端坚果云上的 `.kdbx` 并输入主密码解锁。
- [ ] 可搜索账号、查看/复制密码（Android 13+ 剪贴板自动隐藏明文，到期清空）、查看 TOTP 验证码。
- [ ] 在手机上新增/修改条目后手动同步，电脑端 KeyTree 同步可无损合并看到改动。
- [ ] 开启生物识别快速解锁并锁库后，可用指纹/面容重新解锁；开启高安全模式后缓存清除。
- [ ] 开启防截屏后截屏被拦截、多任务切换界面不可见；切后台超过设定时间后自动锁定。
