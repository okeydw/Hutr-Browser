use anyhow::Result;
use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

pub fn generate_password(length: usize, include_symbols: bool) -> Result<Zeroizing<String>> {
    let clamped = length.clamp(8, 128);
    let alphabet: &[u8] = if include_symbols {
        b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%_-*+?"
    } else {
        b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789"
    };
    let mut out = Zeroizing::new(String::with_capacity(clamped));
    let rng = SystemRandom::new();
    let mut buf = Zeroizing::new([0u8; 64]);
    let limit = 256 - (256 % alphabet.len());
    while out.len() < clamped {
        rng.fill(buf.as_mut())
            .map_err(|_| anyhow::anyhow!("Генератор недоступен"))?;
        for &b in buf.iter() {
            if (b as usize) < limit {
                out.push(alphabet[(b as usize) % alphabet.len()] as char);
                if out.len() == clamped {
                    break;
                }
            }
        }
    }
    Ok(out)
}
