//! Compact cache file: raw u8 masked portraits, a magic header, and a
//! SHA-256 of the bytes before the digest.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use super::cache::{MAX_HEROES, MAX_LABEL_BYTES, hero_label};
use super::{MAX_VARIANTS_PER_HERO, TPL_H, TPL_W};

/// Magic at the start of [`super::cache_path`].
pub const CACHE_BIN_MAGIC: &[u8; 8] = b"SCHUDC01";

/// Binary cache format version. Any other version is refused on load.
pub const CACHE_BIN_VERSION: u32 = 2;

const HEADER_LEN: usize = 8 + 4 + 4 + 4 + 4 + 4;
const DIGEST_LEN: usize = 32;

fn invalid(why: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, why)
}

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn take<'a>(bytes: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8], std::io::Error> {
    let end = at
        .checked_add(n)
        .ok_or_else(|| invalid("truncated cache"))?;
    let slice = bytes
        .get(*at..end)
        .ok_or_else(|| invalid("truncated cache"))?;
    *at = end;
    Ok(slice)
}

fn take_u16(bytes: &[u8], at: &mut usize) -> Result<u16, std::io::Error> {
    let b = take(bytes, at, 2)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

fn take_u32(bytes: &[u8], at: &mut usize) -> Result<u32, std::io::Error> {
    let b = take(bytes, at, 4)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Encode heroes as the compact file. `mp` is the mask pixel count.
pub fn encode(
    heroes: &BTreeMap<String, Vec<Vec<u8>>>,
    mp: usize,
) -> Result<Vec<u8>, std::io::Error> {
    let mut out = Vec::new();
    out.extend_from_slice(CACHE_BIN_MAGIC);
    put_u32(&mut out, CACHE_BIN_VERSION);
    put_u32(&mut out, TPL_W as u32);
    put_u32(&mut out, TPL_H as u32);
    put_u32(&mut out, mp as u32);
    put_u32(&mut out, heroes.len() as u32);
    for (hero, variants) in heroes {
        let label = hero.as_bytes();
        if label.len() > MAX_LABEL_BYTES || label.len() > u16::MAX as usize {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "hero label too long",
            ));
        }
        put_u16(&mut out, label.len() as u16);
        out.extend_from_slice(label);
        if variants.is_empty() || variants.len() > MAX_VARIANTS_PER_HERO {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "variant count out of range",
            ));
        }
        put_u16(&mut out, variants.len() as u16);
        for masked in variants {
            if masked.len() != mp * 3 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "template length mismatch",
                ));
            }
            out.extend_from_slice(masked);
        }
    }
    let digest = Sha256::digest(&out);
    out.extend_from_slice(&digest);
    Ok(out)
}

/// Decode a compact file into hero labels and u8 templates.
///
/// `strict_known_heroes` matches [`super::cache`] save versus load: save
/// refuses unknown labels, load drops them after this returns.
pub fn decode(
    bytes: &[u8],
    mp: usize,
    strict_known_heroes: bool,
) -> Result<BTreeMap<String, Vec<Vec<u8>>>, std::io::Error> {
    if bytes.len() < HEADER_LEN + DIGEST_LEN {
        return Err(invalid("truncated cache"));
    }
    let (body, digest) = bytes.split_at(bytes.len() - DIGEST_LEN);
    if Sha256::digest(body).as_slice() != digest {
        return Err(invalid("cache checksum mismatch"));
    }
    if body.get(..8) != Some(CACHE_BIN_MAGIC.as_slice()) {
        return Err(invalid("not a cache file"));
    }
    let mut at = 8;
    let version = take_u32(body, &mut at)?;
    if version != CACHE_BIN_VERSION {
        return Err(invalid("another file version"));
    }
    let tpl_w = take_u32(body, &mut at)? as usize;
    let tpl_h = take_u32(body, &mut at)? as usize;
    let mask_pixels = take_u32(body, &mut at)? as usize;
    if tpl_w != TPL_W || tpl_h != TPL_H || mask_pixels != mp {
        return Err(invalid("another template geometry"));
    }
    let hero_count = take_u32(body, &mut at)? as usize;
    if hero_count > MAX_HEROES {
        return Err(invalid("too many heroes"));
    }
    let mut heroes = BTreeMap::new();
    for _ in 0..hero_count {
        let label_len = take_u16(body, &mut at)? as usize;
        if label_len == 0 || label_len > MAX_LABEL_BYTES {
            return Err(invalid("hero label too long"));
        }
        let label_bytes = take(body, &mut at, label_len)?;
        let hero = std::str::from_utf8(label_bytes)
            .map_err(|_| invalid("hero label is not a hero key"))?
            .to_string();
        match hero_label(&hero) {
            Some(key) if key == hero => {}
            Some(_) => return Err(invalid("hero label is not a hero key")),
            None if strict_known_heroes => return Err(invalid("hero label is not a hero key")),
            None => {}
        }
        let variant_count = take_u16(body, &mut at)? as usize;
        if variant_count == 0 || variant_count > MAX_VARIANTS_PER_HERO {
            return Err(invalid("variant count out of range"));
        }
        let mut variants = Vec::with_capacity(variant_count);
        for _ in 0..variant_count {
            let masked = take(body, &mut at, mp * 3)?.to_vec();
            variants.push(masked);
        }
        if heroes.insert(hero, variants).is_some() {
            return Err(invalid("hero label is not a hero key"));
        }
    }
    if at != body.len() {
        return Err(invalid("not a cache file"));
    }
    Ok(heroes)
}
