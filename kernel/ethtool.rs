// SPDX-License-Identifier: (GPL-2.0-only OR MIT)
//! Read-only snapshots. Never issue USB commands from ethtool callbacks.
use super::{field, state, Dev};
use crate::{ffi::*, profile::Firmware};
use core::{ffi::c_void, ptr, sync::atomic::Ordering::Relaxed};
use kernel::prelude::*;

pub(super) const NAMES: [&str; 6] = [
    "usb_polls",
    "usb_tx_batches",
    "usb_poll_failures",
    "tx_timeouts",
    "usb_resyncs",
    "usb_resumes",
];
pub(super) const POLLS: usize = 0;
pub(super) const TX_BATCHES: usize = 1;
pub(super) const FAILURES: usize = 2;
pub(super) const TIMEOUT: usize = 3;
pub(super) const RESYNCS: usize = 4;
pub(super) const RESUMES: usize = 5;

#[repr(C, align(64))]
struct Table([u8; SM_ETH_SIZE as usize]);
static mut TABLE: Table = Table([0; SM_ETH_SIZE as usize]);

pub(super) unsafe fn init() {
    // SAFETY: target-header offsets and callback signatures from ethtool_ops.
    // Called once before any device is registered.
    unsafe {
        let ops = (&raw mut TABLE).cast();
        field::<unsafe extern "C" fn(Dev, *mut u8)>(ops, SM_DRVINFO).write(info);
        field::<unsafe extern "C" fn(Dev, i32) -> i32>(ops, SM_SSET).write(count);
        field::<unsafe extern "C" fn(Dev, u32, *mut u8)>(ops, SM_STRINGS).write(strings);
        field::<unsafe extern "C" fn(Dev, *mut c_void, *mut u64)>(ops, SM_STATS).write(stats);
    }
}

pub(super) unsafe fn attach(dev: Dev) {
    // SAFETY: initialized static outlives every registered device.
    unsafe { field::<*const Table>(dev, SM_ETHTOOL).write(&raw const TABLE) }
}

unsafe fn label(dst: *mut u8, len: u32, text: &str) {
    // SAFETY: caller provides a complete fixed-size nonempty string field.
    unsafe {
        ptr::write_bytes(dst, 0, len as usize);
        ptr::copy_nonoverlapping(text.as_ptr(), dst, text.len().min(len as usize - 1));
    }
}

unsafe extern "C" fn info(dev: Dev, out: *mut u8) {
    // SAFETY: ethtool provides a live netdev and writable ethtool_drvinfo.
    unsafe {
        let fw = Firmware((*state(dev)).firmware.load(Relaxed) as u32);
        label(out.add(SM_DRIVER as usize), SM_DRIVER_LEN, "sm2_usb");
        label(out.add(SM_FW as usize), SM_FW_LEN, fw.label());
    }
}

unsafe extern "C" fn count(_: Dev, set: i32) -> i32 {
    if set == SM_SS_STATS as i32 {
        NAMES.len() as i32
    } else {
        EOPNOTSUPP.to_errno()
    }
}

unsafe extern "C" fn strings(_: Dev, set: u32, out: *mut u8) {
    if set == SM_SS_STATS {
        for (i, name) in NAMES.iter().enumerate() {
            // SAFETY: count() advertises exactly this many ETH_GSTRING_LEN slots.
            unsafe { label(out.add(i * SM_STR_LEN as usize), SM_STR_LEN, name) }
        }
    }
}

unsafe extern "C" fn stats(dev: Dev, _: *mut c_void, out: *mut u64) {
    // SAFETY: ethtool allocates count() entries and holds dev during the read.
    unsafe {
        for (i, value) in (*state(dev)).counters.iter().enumerate() {
            out.add(i).write(value.load(Relaxed) as u64);
        }
    }
}
