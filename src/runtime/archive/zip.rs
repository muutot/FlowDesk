//! Minimal ZIP reader/writer for complete local archives.
//!
//! Only stored (0) and deflated (8) entries with UTF-8 names are supported,
//! matching exactly what FlowDesk writes. The reader validates the central
//! directory, local headers, sizes, CRC-32 and path safety so a truncated or
//! modified archive fails closed with an understandable error.

use super::MAX_ARCHIVE_BYTES;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::io::{Read, Write};

const LOCAL_SIG: u32 = 0x0403_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const FLAG_UTF8: u16 = 0x0800;
const MAX_ENTRY_BYTES: usize = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 4096;

#[derive(Debug, Clone)]
pub(super) struct ZipEntry {
    pub(super) name: String,
    pub(super) data: Vec<u8>,
}

fn checked_u32(value: usize, what: &str) -> Result<u32, String> {
    u32::try_from(value).map_err(|_| format!("归档{what}过大，无法写入 ZIP"))
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 512
        || name.starts_with('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.split('/').any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(format!("归档包含无效文件名：{name}"));
    }
    Ok(())
}

pub(super) fn encode(entries: &[ZipEntry]) -> Result<Vec<u8>, String> {
    if entries.len() > MAX_ENTRIES {
        return Err("归档文件条目过多".into());
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        validate_name(&entry.name)?;
        if !seen.insert(entry.name.as_str()) {
            return Err(format!("归档包含重复文件：{}", entry.name));
        }
        if entry.data.len() > MAX_ENTRY_BYTES {
            return Err(format!("归档文件过大：{}", entry.name));
        }
        let name = entry.name.as_bytes();
        let name_len = u16::try_from(name.len()).map_err(|_| "归档文件名过长".to_string())?;
        let crc = crc32fast::hash(&entry.data);
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(&entry.data)
            .map_err(|e| format!("压缩归档文件失败：{e}"))?;
        let compressed = encoder
            .finish()
            .map_err(|e| format!("压缩归档文件失败：{e}"))?;
        let (method, payload): (u16, &[u8]) = if compressed.len() < entry.data.len() {
            (8, &compressed)
        } else {
            (0, &entry.data)
        };
        let offset = checked_u32(out.len(), "偏移")?;
        let uncompressed_len = checked_u32(entry.data.len(), "文件")?;
        let compressed_len = checked_u32(payload.len(), "文件")?;
        out.extend_from_slice(&LOCAL_SIG.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&FLAG_UTF8.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&compressed_len.to_le_bytes());
        out.extend_from_slice(&uncompressed_len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(payload);

        central.extend_from_slice(&CENTRAL_SIG.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&FLAG_UTF8.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&compressed_len.to_le_bytes());
        central.extend_from_slice(&uncompressed_len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let central_offset = checked_u32(out.len(), "目录偏移")?;
    let central_size = checked_u32(central.len(), "目录")?;
    out.extend_from_slice(&central);
    let count = u16::try_from(entries.len()).map_err(|_| "归档文件条目过多".to_string())?;
    out.extend_from_slice(&EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| "归档文件不完整或已被截断".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "归档文件不完整或已被截断".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn find_eocd(bytes: &[u8]) -> Result<usize, String> {
    if bytes.len() < 22 {
        return Err("归档文件不完整或已被截断（缺少 ZIP 结束记录）".into());
    }
    let min = bytes.len().saturating_sub(22 + 65535);
    let mut index = bytes.len() - 22;
    loop {
        if &bytes[index..index + 4] == &EOCD_SIG.to_le_bytes() {
            let comment_len = read_u16(bytes, index + 20)? as usize;
            if index + 22 + comment_len == bytes.len() {
                return Ok(index);
            }
        }
        if index == min {
            break;
        }
        index -= 1;
    }
    Err("归档文件不完整或已被截断（找不到 ZIP 结束记录）".into())
}

pub(super) fn decode(bytes: &[u8]) -> Result<Vec<ZipEntry>, String> {
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err("归档文件超过大小限制".into());
    }
    let eocd = find_eocd(bytes)?;
    let disk = read_u16(bytes, eocd + 4)?;
    let central_disk = read_u16(bytes, eocd + 6)?;
    let count_disk = read_u16(bytes, eocd + 8)?;
    let count = read_u16(bytes, eocd + 10)?;
    if disk != 0 || central_disk != 0 || count_disk != count {
        return Err("不支持分卷 ZIP 归档".into());
    }
    if count == 0xFFFF {
        return Err("不支持 ZIP64 归档".into());
    }
    if count as usize > MAX_ENTRIES {
        return Err("归档文件条目过多".into());
    }
    let central_size = read_u32(bytes, eocd + 12)? as usize;
    let central_offset = read_u32(bytes, eocd + 16)? as usize;
    let central_end = central_offset
        .checked_add(central_size)
        .filter(|end| *end <= eocd)
        .ok_or_else(|| "归档文件目录损坏或不完整".to_string())?;
    let mut pos = central_offset;
    let mut entries = Vec::with_capacity(count as usize);
    let mut seen = std::collections::HashSet::new();
    let mut total_uncompressed: usize = 0;
    for _ in 0..count {
        if pos + 46 > central_end {
            return Err("归档文件目录损坏或不完整".into());
        }
        if read_u32(bytes, pos)? != CENTRAL_SIG {
            return Err("归档文件目录记录无效".into());
        }
        let flags = read_u16(bytes, pos + 8)?;
        if flags & 0x0001 != 0 {
            return Err("不支持加密的 ZIP 归档".into());
        }
        let method = read_u16(bytes, pos + 10)?;
        let crc = read_u32(bytes, pos + 16)?;
        let compressed_len = read_u32(bytes, pos + 20)? as usize;
        let uncompressed_len = read_u32(bytes, pos + 24)? as usize;
        let name_len = read_u16(bytes, pos + 28)? as usize;
        let extra_len = read_u16(bytes, pos + 30)? as usize;
        let comment_len = read_u16(bytes, pos + 32)? as usize;
        let local_offset = read_u32(bytes, pos + 42)? as usize;
        let name_start = pos + 46;
        let name_end = name_start
            .checked_add(name_len)
            .filter(|end| *end <= central_end)
            .ok_or_else(|| "归档文件名损坏".to_string())?;
        let name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| "归档文件名不是有效 UTF-8".to_string())?
            .to_string();
        validate_name(&name)?;
        if !seen.insert(name.clone()) {
            return Err(format!("归档包含重复文件：{name}"));
        }
        let next = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .filter(|end| *end <= central_end)
            .ok_or_else(|| "归档目录记录损坏".to_string())?;
        pos = next;

        if local_offset + 30 > bytes.len() {
            return Err(format!("归档缺少文件内容：{name}"));
        }
        if read_u32(bytes, local_offset)? != LOCAL_SIG {
            return Err(format!("归档文件头损坏：{name}"));
        }
        let local_flags = read_u16(bytes, local_offset + 6)?;
        if local_flags & 0x0001 != 0 {
            return Err("不支持加密的 ZIP 归档".into());
        }
        let local_method = read_u16(bytes, local_offset + 8)?;
        let local_name_len = read_u16(bytes, local_offset + 26)? as usize;
        let local_extra_len = read_u16(bytes, local_offset + 28)? as usize;
        if local_method != method {
            return Err(format!("归档文件压缩方式不一致：{name}"));
        }
        let local_name_start = local_offset + 30;
        let local_name_end = local_name_start
            .checked_add(local_name_len)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| format!("归档文件头损坏：{name}"))?;
        if &bytes[local_name_start..local_name_end] != name.as_bytes() {
            return Err(format!("归档文件名与目录不一致：{name}"));
        }
        let data_start = local_name_end
            .checked_add(local_extra_len)
            .ok_or_else(|| format!("归档文件头损坏：{name}"))?;
        let data_end = data_start
            .checked_add(compressed_len)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| format!("归档缺少文件内容：{name}"))?;
        if uncompressed_len > MAX_ENTRY_BYTES {
            return Err(format!("归档文件过大：{name}"));
        }
        total_uncompressed = total_uncompressed
            .checked_add(uncompressed_len)
            .filter(|total| *total <= MAX_ARCHIVE_BYTES)
            .ok_or_else(|| "归档解压后超过大小限制".to_string())?;
        let payload = &bytes[data_start..data_end];
        let data = match method {
            0 => payload.to_vec(),
            8 => {
                let mut decoder = DeflateDecoder::new(payload);
                let mut data = Vec::with_capacity(uncompressed_len.min(1024 * 1024));
                let mut chunk = [0u8; 16 * 1024];
                loop {
                    let read = decoder
                        .read(&mut chunk)
                        .map_err(|e| format!("解压归档文件失败（{name}）：{e}"))?;
                    if read == 0 {
                        break;
                    }
                    if data.len() + read > MAX_ENTRY_BYTES {
                        return Err(format!("归档文件解压后过大：{name}"));
                    }
                    data.extend_from_slice(&chunk[..read]);
                }
                data
            }
            _ => return Err(format!("不支持的 ZIP 压缩方式（{method}）：{name}")),
        };
        if data.len() != uncompressed_len {
            return Err(format!("归档文件大小不一致：{name}"));
        }
        if crc32fast::hash(&data) != crc {
            return Err(format!("归档文件 CRC 校验失败：{name}"));
        }
        entries.push(ZipEntry { name, data });
    }
    if pos != central_end {
        return Err("归档文件目录长度不一致".into());
    }
    Ok(entries)
}
