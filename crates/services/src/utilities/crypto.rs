use base64::{Engine, engine::general_purpose::STANDARD};
use cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray};
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    pub algorithm: String,
    pub mode: String,
    pub padding: String,
    pub bits: usize,
    pub key: String,
    pub iv: String,
    pub key_hex: bool,
    pub iv_hex: bool,
    pub gbk: bool,
    pub hex: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            algorithm: "AES".into(),
            mode: "CBC".into(),
            padding: "PKCS7".into(),
            bits: 128,
            key: String::new(),
            iv: String::new(),
            key_hex: false,
            iv_hex: false,
            gbk: false,
            hex: false,
        }
    }
}
fn invalid() -> String {
    "tools.crypto.invalid".into()
}
pub fn bytes(text: &str, hex: bool) -> Result<Vec<u8>, String> {
    if !hex {
        return Ok(text.as_bytes().to_vec());
    }
    let text = text.trim();
    if !text.len().is_multiple_of(2) {
        return Err(invalid());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| {
            text.get(i..i + 2)
                .and_then(|s| u8::from_str_radix(s, 16).ok())
                .ok_or_else(invalid)
        })
        .collect()
}
pub fn run(s: &Settings, input: &str, decrypt: bool) -> Result<String, String> {
    if input.len() > super::LIMIT {
        return Err("tools.limit".into());
    }
    let key = bytes(&s.key, s.key_hex)?;
    let iv = if s.mode == "ECB" {
        Vec::new()
    } else {
        bytes(&s.iv, s.iv_hex)?
    };
    let mut data = if decrypt {
        if s.hex {
            bytes(input, true)?
        } else {
            STANDARD
                .decode(input.split_whitespace().collect::<String>())
                .map_err(|_| invalid())?
        }
    } else if s.gbk {
        let (b, _, bad) = encoding_rs::GBK.encode(input);
        if bad {
            return Err(invalid());
        }
        b.into_owned()
    } else {
        input.as_bytes().to_vec()
    };
    if s.algorithm == "AES" && key.len() * 8 != s.bits {
        return Err(invalid());
    }
    if s.mode == "GCM" {
        use aes_gcm::aead::Aead;
        if s.algorithm != "AES" || iv.len() != 12 {
            return Err(invalid());
        }
        macro_rules! gcm {
            ($ty:ty) => {{
                let cipher = <$ty>::new_from_slice(&key).map_err(|_| invalid())?;
                let nonce = aes_gcm::Nonce::from_slice(&iv);
                data = if decrypt {
                    cipher.decrypt(nonce, data.as_ref())
                } else {
                    cipher.encrypt(nonce, data.as_ref())
                }
                .map_err(|_| invalid())?;
            }};
        }
        match s.bits {
            128 => gcm!(aes_gcm::Aes128Gcm),
            192 => gcm!(aes_gcm::AesGcm<aes::Aes192,cipher::consts::U12>),
            256 => gcm!(aes_gcm::Aes256Gcm),
            _ => return Err(invalid()),
        }
    } else {
        macro_rules! process {
            ($ty:ty) => {{
                let cipher = <$ty>::new_from_slice(&key).map_err(|_| invalid())?;
                blocks(&cipher, &mut data, &iv, &s.mode, &s.padding, decrypt)?;
            }};
        }
        match s.algorithm.as_str() {
            "AES" => match s.bits {
                128 => process!(aes::Aes128),
                192 => process!(aes::Aes192),
                256 => process!(aes::Aes256),
                _ => return Err(invalid()),
            },
            "DES" => process!(des::Des),
            _ => return Err(invalid()),
        }
    }
    if decrypt {
        if s.gbk {
            let (text, _, bad) = encoding_rs::GBK.decode(&data);
            if bad {
                return Err(invalid());
            }
            Ok(text.into_owned())
        } else {
            String::from_utf8(data).map_err(|_| invalid())
        }
    } else if s.hex {
        Ok(data.iter().map(|b| format!("{b:02x}")).collect())
    } else {
        Ok(STANDARD.encode(data))
    }
}
fn blocks<C: BlockEncrypt + BlockDecrypt>(
    c: &C,
    data: &mut Vec<u8>,
    iv: &[u8],
    mode: &str,
    padding: &str,
    decrypt: bool,
) -> Result<(), String> {
    use cipher::typenum::Unsigned;
    let n = C::BlockSize::USIZE;
    if mode == "CTS" {
        if n != 16 || iv.len() != n || data.len() < n {
            return Err(invalid());
        }
        let d = if data.len().is_multiple_of(n) {
            n
        } else {
            data.len() % n
        };
        if data.len() == n {
            return blocks(c, data, iv, "CBC", "None", decrypt);
        }
        if !decrypt {
            let original = data.len();
            data.resize(original + (n - d) % n, 0);
            blocks(c, data, iv, "CBC", "None", false)?;
            let end = data.len();
            let first = data[end - 2 * n..end - n].to_vec();
            let last = data[end - n..].to_vec();
            data.truncate(end - 2 * n);
            data.extend(last);
            data.extend(&first[..d]);
        } else {
            let split = data.len() - n - d;
            let prefix = data[..split].to_vec();
            let last = data[split..split + n].to_vec();
            let truncated = data[split + n..].to_vec();
            let mut inverse = GenericArray::clone_from_slice(&last);
            c.decrypt_block(&mut inverse);
            let mut stolen = truncated.clone();
            stolen.extend_from_slice(&inverse[d..]);
            let partial = (0..d)
                .map(|i| inverse[i] ^ truncated[i])
                .collect::<Vec<_>>();
            let mut full = prefix;
            full.extend(stolen);
            blocks(c, &mut full, iv, "CBC", "None", true)?;
            full.extend(partial);
            *data = full;
        }
        return Ok(());
    }
    if mode != "ECB" && iv.len() != n {
        return Err(invalid());
    }
    if ["CTR", "CFB", "OFB"].contains(&mode) {
        let mut state = iv.to_vec();
        for chunk in data.chunks_mut(n) {
            let mut stream = GenericArray::clone_from_slice(&state);
            c.encrypt_block(&mut stream);
            let original = chunk.to_vec();
            for (i, b) in chunk.iter_mut().enumerate() {
                *b ^= stream[i];
            }
            match mode {
                "CTR" => {
                    for b in state.iter_mut().rev() {
                        let (v, carry) = b.overflowing_add(1);
                        *b = v;
                        if !carry {
                            break;
                        }
                    }
                }
                "OFB" => state.copy_from_slice(&stream),
                _ => {
                    let source = if decrypt { &original[..] } else { &chunk[..] };
                    state[..source.len()].copy_from_slice(source);
                }
            }
        }
        return Ok(());
    }
    if mode != "CBC" && mode != "ECB" {
        return Err(invalid());
    }
    if !decrypt {
        let count = n - data.len() % n;
        match padding {
            "PKCS7" => data.extend(std::iter::repeat_n(count as u8, count)),
            "Zeros" => {
                if count < n {
                    data.extend(std::iter::repeat_n(0, count));
                }
            }
            "ANSI X9.23" => {
                data.extend(std::iter::repeat_n(0, count - 1));
                data.push(count as u8);
            }
            "ISO10126" => {
                use rand::RngCore;
                let start = data.len();
                data.resize(start + count, 0);
                rand::rng().fill_bytes(&mut data[start..]);
                *data.last_mut().unwrap() = count as u8;
            }
            "None" => {}
            _ => return Err(invalid()),
        }
    }
    if !data.len().is_multiple_of(n) {
        return Err(invalid());
    }
    let mut previous = iv.to_vec();
    for chunk in data.chunks_mut(n) {
        let original = chunk.to_vec();
        let mut block = GenericArray::clone_from_slice(chunk);
        if decrypt {
            c.decrypt_block(&mut block);
            if mode == "CBC" {
                for (i, b) in block.iter_mut().enumerate() {
                    *b ^= previous[i];
                }
                previous = original;
            }
        } else {
            if mode == "CBC" {
                for (i, b) in block.iter_mut().enumerate() {
                    *b ^= previous[i];
                }
            }
            c.encrypt_block(&mut block);
            if mode == "CBC" {
                previous = block.to_vec();
            }
        }
        chunk.copy_from_slice(&block);
    }
    if decrypt {
        match padding {
            "None" => {}
            "Zeros" => {
                while data.last() == Some(&0) {
                    data.pop();
                }
            }
            "PKCS7" | "ANSI X9.23" | "ISO10126" => {
                let count = *data.last().ok_or_else(invalid)? as usize;
                if count == 0 || count > n || count > data.len() {
                    return Err(invalid());
                }
                let tail = &data[data.len() - count..];
                if padding == "PKCS7" && tail.iter().any(|&b| b != count as u8)
                    || padding == "ANSI X9.23" && tail[..count - 1].iter().any(|&b| b != 0)
                {
                    return Err(invalid());
                }
                data.truncate(data.len() - count);
            }
            _ => return Err(invalid()),
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nist_cbc_vector() {
        let s = Settings {
            key: "2b7e151628aed2a6abf7158809cf4f3c".into(),
            iv: "000102030405060708090a0b0c0d0e0f".into(),
            key_hex: true,
            iv_hex: true,
            padding: "None".into(),
            hex: true,
            ..Default::default()
        };
        let key = bytes(&s.key, true).unwrap();
        let iv = bytes(&s.iv, true).unwrap();
        let mut data = bytes("6bc1bee22e409f96e93d7e117393172a", true).unwrap();
        blocks(
            &aes::Aes128::new_from_slice(&key).unwrap(),
            &mut data,
            &iv,
            "CBC",
            "None",
            false,
        )
        .unwrap();
        assert!(data == bytes("7649abac8119b246cee98e9b12e9197d", true).unwrap());
    }
    #[test]
    fn cts_and_gcm_roundtrip_and_reject_tampering() {
        for mode in ["CTS", "GCM"] {
            for bits in [128, 192, 256] {
                for n in [16, 17, 31, 32, 33, 64] {
                    let s = Settings {
                        mode: mode.into(),
                        bits,
                        key: "k".repeat(bits / 8),
                        iv: "i".repeat(if mode == "GCM" { 12 } else { 16 }),
                        ..Default::default()
                    };
                    let text = "x".repeat(n);
                    let encoded = run(&s, &text, false).unwrap();
                    assert!(run(&s, &encoded, true).unwrap() == text);
                    if mode == "GCM" {
                        let mut bytes = STANDARD.decode(&encoded).unwrap();
                        bytes[0] ^= 1;
                        assert!(run(&s, &STANDARD.encode(bytes), true).is_err());
                    }
                }
            }
        }
    }
    #[test]
    fn des_known_vector_and_padding_validation() {
        let c = des::Des::new_from_slice(&bytes("133457799BBCDFF1", true).unwrap()).unwrap();
        let mut value = bytes("0123456789ABCDEF", true).unwrap();
        blocks(&c, &mut value, &[], "ECB", "None", false).unwrap();
        assert!(value == bytes("85E813540F0AB405", true).unwrap());
        for padding in ["PKCS7", "ANSI X9.23", "ISO10126"] {
            let s = Settings {
                key: "k".repeat(16),
                iv: "i".repeat(16),
                padding: padding.into(),
                ..Default::default()
            };
            let encoded = run(&s, "", false).unwrap();
            assert!(run(&s, &encoded, true).unwrap().is_empty());
        }
        assert!(run(&Settings::default(), "test", false).is_err());
    }
    #[test]
    fn roundtrips() {
        for algorithm in ["AES", "DES"] {
            for mode in ["CBC", "ECB", "CTR", "CFB", "OFB"] {
                let n = if algorithm == "AES" { 16 } else { 8 };
                let s = Settings {
                    algorithm: algorithm.into(),
                    mode: mode.into(),
                    key: "a".repeat(n),
                    iv: "b".repeat(n),
                    ..Default::default()
                };
                let encrypted = run(&s, "中文测试", false).unwrap();
                assert!(run(&s, &encrypted, true).unwrap() == "中文测试");
            }
        }
    }
}
