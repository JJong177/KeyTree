import { computed, reactive, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";

export function hasTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export interface PlatformState {
  os: string;
  isMobile: boolean;
  isAndroid: boolean;
  nativeArgon2: boolean;
  ready: boolean;
}

function guessAndroidFromUA(): boolean {
  if (typeof navigator === "undefined") return false;
  return /Android/i.test(navigator.userAgent || "");
}

const initialAndroid = guessAndroidFromUA();

export const platform = reactive<PlatformState>({
  os: initialAndroid ? "android" : "windows",
  isMobile: initialAndroid,
  isAndroid: initialAndroid,
  nativeArgon2: false,
  ready: false,
});

export const biometricLabel = computed(() =>
  platform.isAndroid ? "生物识别（指纹 / 面容）" : "Windows Hello"
);

export const biometricShortLabel = computed(() =>
  platform.isAndroid ? "生物识别" : "Hello"
);

let initPromise: Promise<void> | null = null;

export function initPlatform(): Promise<void> {
  if (initPromise) return initPromise;
  initPromise = (async () => {
    if (!hasTauriRuntime()) {
      platform.ready = true;
      return;
    }
    try {
      const info = await invoke<{
        os: string;
        isMobile: boolean;
        isAndroid: boolean;
        nativeArgon2: boolean;
      }>("platform_info");
      platform.os = info.os;
      platform.isMobile = info.isMobile;
      platform.isAndroid = info.isAndroid;
      platform.nativeArgon2 = info.nativeArgon2;
    } catch {
      // Fallback to UA guess when running in test harness or older backend.
    } finally {
      platform.ready = true;
    }
  })();
  return initPromise;
}

/** Reactive narrow-viewport flag (< 768px), used for phone single-stack layout. */
export const isNarrowViewport = ref(
  typeof window !== "undefined" ? window.innerWidth < 768 : false
);

let mediaAttached = false;
export function installViewportObserver(): void {
  if (mediaAttached || typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return;
  }
  mediaAttached = true;
  const mq = window.matchMedia("(max-width: 767px)");
  isNarrowViewport.value = mq.matches;
  const update = (event: MediaQueryListEvent) => {
    isNarrowViewport.value = event.matches;
  };
  if (typeof mq.addEventListener === "function") {
    mq.addEventListener("change", update);
  } else {
    mq.addListener(update);
  }
}
