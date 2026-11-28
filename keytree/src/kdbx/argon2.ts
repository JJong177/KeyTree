import { invoke } from "@tauri-apps/api/core";
import { hasTauriRuntime } from "../lib/platform";
import type { Kdbxweb } from "./kdbxweb";

type Argon2Browser = {
  hash(opts: {
    pass: Uint8Array;
    salt: Uint8Array;
    time: number;
    mem: number;
    hashLen: number;
    parallelism: number;
    type: number;
    version: number;
  }): Promise<{ hash: Uint8Array | ArrayBuffer }>;
};

/** 同样按能力探测剥壳：argon2-browser 也是 UMD，同样没有 default。 */
function unwrapArgon2(mod: unknown): Argon2Browser | null {
  let cur: unknown = mod;
  for (let depth = 0; depth < 6; depth++) {
    if (!cur || typeof cur !== "object") return null;
    const candidate = cur as Record<string, unknown>;
    if (typeof candidate.hash === "function") return cur as Argon2Browser;
    cur = candidate.default;
  }
  return null;
}

let installed = false;
let wasmArgon2Promise: Promise<Argon2Browser> | null = null;
let nativeArgon2Broken = false;

async function loadWasmArgon2(): Promise<Argon2Browser> {
  if (!wasmArgon2Promise) {
    wasmArgon2Promise = import("argon2-browser/dist/argon2-bundled.min.js").then((mod: unknown) => {
      const argon2 = unwrapArgon2(mod);
      if (!argon2) throw new Error("argon2 引擎加载异常");
      return argon2;
    });
  }
  return wasmArgon2Promise;
}

function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
}

/**
 * 注入 Argon2 实现到 kdbxweb：
 * - 在 Tauri 原生环境（尤其是 Android 手机端），优先走 Rust 原生 argon2_hash 命令，
 *   避免 WebView 下 WASM 派生 64~256 MiB 内存耗时过长或内存受限；
 * - 若运行在浏览器预览/测试环境或原生命令不可用，自动回落到 argon2-browser WASM。
 */
export async function installArgon2(kdbxweb: Kdbxweb): Promise<void> {
  if (installed) return;

  if (!hasTauriRuntime()) {
    // 非 Tauri 环境提前验证 WASM 可加载
    await loadWasmArgon2();
  }

  kdbxweb.CryptoEngine.setArgon2Impl(
    async (password, salt, memory, iterations, length, parallelism, type, version) => {
      if (hasTauriRuntime() && !nativeArgon2Broken) {
        try {
          const out = await invoke<number[]>("argon2_hash", {
            password: Array.from(new Uint8Array(password)),
            salt: Array.from(new Uint8Array(salt)),
            memory,
            iterations,
            length,
            parallelism,
            variant: type,
            version,
          });
          return toArrayBuffer(new Uint8Array(out));
        } catch (err) {
          // 仅在命令不存在/测试环境未实现时回落 WASM；参数错误直接向上抛出
          const text = typeof err === "string" ? err : err instanceof Error ? err.message : "";
          if (text.startsWith("ARGON2_")) throw err;
          nativeArgon2Broken = true;
        }
      }

      const argon2 = await loadWasmArgon2();
      const res = await argon2.hash({
        pass: new Uint8Array(password),
        salt: new Uint8Array(salt),
        time: iterations,
        mem: memory,
        hashLen: length,
        parallelism,
        type,
        version,
      });
      const out = res.hash instanceof Uint8Array ? res.hash : new Uint8Array(res.hash);
      return toArrayBuffer(out);
    }
  );
  installed = true;
}
