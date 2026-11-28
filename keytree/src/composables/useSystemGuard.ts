import { onBeforeUnmount, onMounted, watch } from "vue";
import * as tauriCore from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useVault } from "./useVault";
import { settings } from "../lib/settings";
import { toast } from "../lib/toast";
import { platform } from "../lib/platform";

const { invoke } = tauriCore;
type AndroidPluginListener = { unregister(): Promise<void> };

/**
 * 系统级守卫：
 * 1. Windows：Rust 侧隐藏窗口监听「锁屏 / 休眠」，事件一到立即锁定库
 * 2. Android：监听原生 Activity 生命周期（onStop/onStart）与 WebView visibilitychange，
 *    切后台先刷盘防丢修改，并按 settings.backgroundLockSeconds 自动锁定
 * 3. 托盘菜单「锁定」：桌面端 Rust 侧定向发给主窗口的事件
 * 4. 窗口防截屏：Windows 设 display affinity；Android 设 FLAG_SECURE
 */
export function useSystemGuard(): void {
  const { unlocked, lock, flushSave, error } = useVault();
  let unlisten: UnlistenFn | undefined;
  let unlistenTray: UnlistenFn | undefined;
  let androidListener: AndroidPluginListener | undefined;
  let backgroundAt: number | null = null;
  let backgroundTimer: number | undefined;

  function clearBackgroundTimer(): void {
    if (backgroundTimer !== undefined) {
      window.clearTimeout(backgroundTimer);
      backgroundTimer = undefined;
    }
  }

  function lockForBackground(reason: string): void {
    clearBackgroundTimer();
    backgroundAt = null;
    if (!unlocked.value) return;
    void invoke("clear_secret_clipboard").catch(() => {});
    void lock({ force: true }).then((locked) => {
      if (locked) toast(error.value || `${reason}，密码库已锁定`, error.value ? 6000 : 3000);
    });
  }

  function handleBackground(at = Date.now()): void {
    if (!platform.isMobile) return;
    void flushSave();
    if (!unlocked.value) return;
    const delaySec = settings.backgroundLockSeconds;
    if (delaySec < 0) return;
    if (delaySec === 0) {
      lockForBackground("已切换到后台");
      return;
    }
    if (backgroundAt === null) {
      backgroundAt = at;
    }
    clearBackgroundTimer();
    backgroundTimer = window.setTimeout(() => {
      lockForBackground("后台超时");
    }, delaySec * 1000);
  }

  function handleForeground(now = Date.now()): void {
    clearBackgroundTimer();
    if (!platform.isMobile || backgroundAt === null) {
      backgroundAt = null;
      return;
    }
    const elapsedMs = now - backgroundAt;
    backgroundAt = null;
    const delaySec = settings.backgroundLockSeconds;
    if (unlocked.value && delaySec >= 0 && elapsedMs >= delaySec * 1000) {
      lockForBackground("离开应用超时");
    }
  }

  function onVisibilityChange(): void {
    if (document.hidden) handleBackground(Date.now());
    else handleForeground(Date.now());
  }

  function applyProtection(): void {
    invoke("set_screenshot_protection", {
      enable: settings.screenshotProtection,
    }).catch(() => {
      // 设不上就算了（非支持平台 / 权限异常），不阻塞启动
    });
  }

  onMounted(async () => {
    applyProtection();
    // WebView2 子窗口的创建时机不确定，稍后再补一次，尽量把内容窗口都罩住
    if (!platform.isMobile) {
      window.setTimeout(applyProtection, 2000);
    }

    document.addEventListener("visibilitychange", onVisibilityChange);

    try {
      unlisten = await listen<string>("keytree:system-lock", (event) => {
        if (!unlocked.value) return;
        const why = event.payload === "suspend" ? "系统休眠" : "屏幕锁定";
        void lock({ force: true }).then((locked) => {
          if (locked) toast(error.value || `${why}，密码库已锁定`, error.value ? 6000 : 3000);
        });
      });

      // 托盘菜单「锁定」：Rust 侧定向发给主窗口
      unlistenTray = await listen("keytree:tray-lock", () => {
        if (!unlocked.value) return;
        void lock().then((locked) => {
          toast(locked ? "已从托盘锁定" : error.value || "锁定已取消，请先保存或另存副本", locked ? 2000 : 6000);
        });
      });
    } catch {
      // 非 Tauri 环境跳过原生事件监听
    }

    if (platform.isAndroid && typeof tauriCore.addPluginListener === "function") {
      try {
        androidListener = await tauriCore.addPluginListener<{ state: string; at?: number }>(
          "keytree-android",
          "lifecycle",
          (payload) => {
            if (payload.state === "background") handleBackground(payload.at ?? Date.now());
            else if (payload.state === "foreground") handleForeground(payload.at ?? Date.now());
          }
        );
      } catch {
        // Fallback to document.visibilitychange already registered above
      }
    }
  });

  onBeforeUnmount(() => {
    clearBackgroundTimer();
    document.removeEventListener("visibilitychange", onVisibilityChange);
    unlisten?.();
    unlistenTray?.();
    void androidListener?.unregister().catch(() => {});
  });

  watch(unlocked, (isUnlocked) => {
    if (!isUnlocked) {
      clearBackgroundTimer();
      backgroundAt = null;
    }
  });

  // 设置里开关防截屏时立即生效
  watch(() => settings.screenshotProtection, applyProtection);
}
