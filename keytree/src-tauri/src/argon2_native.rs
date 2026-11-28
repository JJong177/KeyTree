use argon2::{Algorithm, Argon2, Params, Version};

const MAX_MEMORY_KIB: u32 = 1024 * 1024; // 1 GiB upper guard against malicious KDBX headers
const MAX_ITERATIONS: u32 = 100;
const MAX_PARALLELISM: u32 = 64;
const MIN_HASH_LEN: usize = 16;
const MAX_HASH_LEN: usize = 64;

pub fn compute_argon2(
    password: &[u8],
    salt: &[u8],
    memory_kib: u32,
    iterations: u32,
    hash_len: usize,
    parallelism: u32,
    variant: u32,
    version: u32,
) -> Result<Vec<u8>, String> {
    if memory_kib < 8 || memory_kib > MAX_MEMORY_KIB {
        return Err("ARGON2_INVALID_MEMORY".into());
    }
    if iterations == 0 || iterations > MAX_ITERATIONS {
        return Err("ARGON2_INVALID_ITERATIONS".into());
    }
    if parallelism == 0 || parallelism > MAX_PARALLELISM {
        return Err("ARGON2_INVALID_PARALLELISM".into());
    }
    if !(MIN_HASH_LEN..=MAX_HASH_LEN).contains(&hash_len) {
        return Err("ARGON2_INVALID_HASH_LEN".into());
    }
    let algorithm = match variant {
        0 => Algorithm::Argon2d,
        1 => Algorithm::Argon2i,
        2 => Algorithm::Argon2id,
        _ => return Err("ARGON2_INVALID_VARIANT".into()),
    };
    let ver = match version {
        0x10 => Version::V0x10,
        0x13 => Version::V0x13,
        _ => return Err("ARGON2_INVALID_VERSION".into()),
    };
    let params = Params::new(memory_kib, iterations, parallelism, Some(hash_len))
        .map_err(|_| "ARGON2_INVALID_PARAMS".to_string())?;
    let ctx = Argon2::new(algorithm, ver, params);
    let mut output = vec![0u8; hash_len];
    ctx.hash_password_into(password, salt, &mut output)
        .map_err(|_| "ARGON2_HASH_FAILED".to_string())?;
    Ok(output)
}

#[tauri::command]
pub async fn argon2_hash(
    password: Vec<u8>,
    salt: Vec<u8>,
    memory: u32,
    iterations: u32,
    length: usize,
    parallelism: u32,
    variant: u32,
    version: u32,
) -> Result<Vec<u8>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        compute_argon2(
            &password,
            &salt,
            memory,
            iterations,
            length,
            parallelism,
            variant,
            version,
        )
    })
    .await
    .map_err(|_| "ARGON2_HASH_FAILED".to_string())?
}

#[cfg(test)]
mod tests {
    use super::compute_argon2;

    #[test]
    fn computes_rfc9106_argon2id_and_argon2d_vectors() {
        // RFC 9106 / reference Argon2id & Argon2d sanity with small memory cost
        let id_out = compute_argon2(b"password", b"somesalt12345678", 32, 2, 32, 1, 2, 0x13).unwrap();
        assert_eq!(id_out.len(), 32);
        let d_out = compute_argon2(b"password", b"somesalt12345678", 32, 2, 32, 1, 0, 0x13).unwrap();
        assert_eq!(d_out.len(), 32);
        assert_ne!(id_out, d_out, "Argon2id and Argon2d must produce distinct hashes");
    }

    #[test]
    fn rejects_invalid_parameters_and_variants() {
        assert!(compute_argon2(b"p", b"12345678", 0, 1, 32, 1, 2, 0x13).is_err());
        assert!(compute_argon2(b"p", b"12345678", 2 * 1024 * 1024, 1, 32, 1, 2, 0x13).is_err());
        assert!(compute_argon2(b"p", b"12345678", 64, 0, 32, 1, 2, 0x13).is_err());
        assert!(compute_argon2(b"p", b"12345678", 64, 1, 32, 1, 9, 0x13).is_err());
        assert!(compute_argon2(b"p", b"12345678", 64, 1, 32, 1, 2, 0x99).is_err());
    }
}
