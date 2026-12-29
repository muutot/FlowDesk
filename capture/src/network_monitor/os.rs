use super::*;

/// Read cumulative octet counters from the OS.
///
/// NDIS filter interfaces (`NIIF_FILTER_INTERFACE`) mirror the counters of
/// the adapter they are attached to; including them would double-count every
/// byte. The software loopback is excluded as well.
#[cfg(windows)]
pub fn read_interfaces() -> Result<Vec<InterfaceSample>, String> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::{
        IfOperStatusUp, NIIF_FILTER_INTERFACE, NIIF_HARDWARE_INTERFACE,
    };
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;

    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: GetIfTable2 writes a valid table pointer on success. The rows
    // are copied out immediately and the table is always released below.
    let status = unsafe { GetIfTable2(&mut table) };
    if status != 0 {
        return Err(format!("读取网络接口计数器失败（错误码 {status}）"));
    }
    if table.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: a non-null table from GetIfTable2 has NumEntries valid rows.
    let rows: Vec<MIB_IF_ROW2> = unsafe {
        let table_ref = &*table;
        let count = table_ref.NumEntries as usize;
        std::slice::from_raw_parts(table_ref.Table.as_ptr(), count).to_vec()
    };
    // SAFETY: the pointer came from GetIfTable2 and is freed exactly once.
    unsafe { FreeMibTable(table as *const core::ffi::c_void) };

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let flags = row.InterfaceAndOperStatusFlags._bitfield;
        if flags & (NIIF_FILTER_INTERFACE as u8) != 0 {
            continue;
        }
        if row.Type == IF_TYPE_SOFTWARE_LOOPBACK {
            continue;
        }
        // SAFETY: the union's Value field is a plain u64.
        let luid = unsafe { row.InterfaceLuid.Value };
        let id = guid_id(&row.InterfaceGuid, luid);
        let alias = utf16z(&row.Alias);
        let description = utf16z(&row.Description);
        let name = if alias.is_empty() {
            if description.is_empty() {
                id.clone()
            } else {
                description.clone()
            }
        } else {
            alias
        };
        let description = if description.is_empty() {
            name.clone()
        } else {
            description
        };
        out.push(InterfaceSample {
            id,
            name,
            description,
            if_type: row.Type,
            is_up: row.OperStatus == IfOperStatusUp,
            is_hardware: flags & (NIIF_HARDWARE_INTERFACE as u8) != 0,
            link_speed_bps: row.TransmitLinkSpeed.max(row.ReceiveLinkSpeed),
            in_octets: row.InOctets,
            out_octets: row.OutOctets,
        });
    }
    Ok(out)
}

#[cfg(windows)]
pub(super) fn guid_id(g: &windows_sys::core::GUID, luid: u64) -> String {
    if g.data1 == 0 && g.data2 == 0 && g.data3 == 0 && g.data4 == [0; 8] {
        return format!("luid:{luid:016X}");
    }
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

#[cfg(windows)]
pub(super) fn utf16z(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[cfg(not(windows))]
pub fn read_interfaces() -> Result<Vec<InterfaceSample>, String> {
    Ok(Vec::new())
}
