// SPDX-License-Identifier: (GPL-2.0-only OR MIT)
//! CAN core owns the netdev. Private storage holds can_priv followed by State.
//! Offsets come from the target kernel headers, including anonymous unions.
use crate::{
    ffi::*,
    profile::{Bitrate, Channel, Mode},
    protocol::TxBatch,
    rx,
    transport::Transport,
    usb, EFF, MAX_TX, RTR,
};
use core::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr,
    sync::atomic::{AtomicUsize, Ordering::*},
};
use kernel::{
    prelude::*,
    sync::{Arc, Mutex},
};

#[path = "ethtool.rs"]
mod ethtool;

type Dev = *mut net_device;
const RATES: [Bitrate; 4] = [Bitrate::K125, Bitrate::K250, Bitrate::K500, Bitrate::M1];
const N: usize = 128;
struct State {
    io: Arc<Mutex<Transport>>,
    channel: Channel,
    secondary: Dev,
    firmware: AtomicUsize,
    counters: [AtomicUsize; ethtool::NAMES.len()],
    task: *mut task_struct,
    head: AtomicUsize,
    tail: AtomicUsize,
    slots: [core::mem::MaybeUninit<can_frame>; N],
}
const EXTRA: usize = (SM_CAN_SIZE as usize + 7) & !7;
const _: () = assert!(core::mem::align_of::<State>() <= 8 && size_of::<usize>() == 8);

#[repr(C, align(64))]
struct Ops([u8; SM_OPS_SIZE as usize]);
static mut OPS: Ops = Ops([0; SM_OPS_SIZE as usize]);

// SAFETY contract: callers use the matching target field type and the base
// of the live object identified by layout.h. No references span C callbacks.
fn field<T>(p: Dev, offset: u32) -> *mut T {
    p.wrapping_byte_add(offset as usize).cast()
}
fn state(dev: Dev) -> *mut State {
    field(dev, SM_PRIV + EXTRA as u32)
}
unsafe fn count(dev: Dev, offset: u32, n: usize) {
    // SAFETY: net_device_stats counters are aligned unsigned longs on x86_64.
    unsafe {
        (*field::<AtomicUsize>(dev, offset)).fetch_add(n, Relaxed);
    }
}

pub(super) unsafe fn init_ops() {
    // SAFETY: initialized once before registration, immutable thereafter.
    unsafe {
        ethtool::init();
        let ops = (&raw mut OPS).cast();
        field::<unsafe extern "C" fn(Dev) -> i32>(ops, SM_OPEN)
            .write(open as unsafe extern "C" fn(Dev) -> i32);
        field::<unsafe extern "C" fn(Dev) -> i32>(ops, SM_STOP)
            .write(stop as unsafe extern "C" fn(Dev) -> i32);
        field::<unsafe extern "C" fn(*mut sk_buff, Dev) -> i32>(ops, SM_XMIT)
            .write(xmit as unsafe extern "C" fn(*mut sk_buff, Dev) -> i32);
    }
}

pub(super) unsafe fn attach(intf: *mut usb::usb_interface) -> i32 {
    // SAFETY: parent is the containing USB device. alloc_candev_mqs
    // provides aligned zeroed private storage. No callbacks until register.
    unsafe {
        let parent = (*intf)
            .dev
            .parent
            .byte_sub(offset_of!(usb::usb_device, dev))
            .cast::<usb::usb_device>();
        let io = Transport::new(parent.cast(), (*parent).devnum as u32);
        let shared = match Arc::pin_init(kernel::new_mutex!(io), GFP_KERNEL) {
            Ok(io) => io,
            Err(e) => return e.to_errno(),
        };
        let primary = match register(intf, shared.clone(), Channel::Can1) {
            Ok(dev) => dev,
            Err(e) => return e.to_errno(),
        };
        let option = crate::module_parameters::experimental_can.value();
        if let Ok(Some(channel)) = Channel::secondary(option) {
            match register(intf, shared, channel) {
                Ok(second) => (*state(primary)).secondary = second,
                Err(e) => {
                    release(primary);
                    return e.to_errno();
                }
            }
        }
        (*intf).dev.driver_data = primary.cast();
        0
    }
}

unsafe fn register(
    intf: *mut usb::usb_interface,
    io: Arc<Mutex<Transport>>,
    channel: Channel,
) -> Result<Dev> {
    // SAFETY: CAN core supplies zeroed private storage. Initialize nonzero
    // fields before publishing the netdev, and release them on any failure.
    unsafe {
        let dev = alloc_candev_mqs((EXTRA + size_of::<State>()) as i32, 0, 1, 1);
        if dev.is_null() {
            return Err(ENOMEM);
        }
        let s = state(dev);
        (&raw mut (*s).io).write(io);
        (*s).channel = channel;
        field::<u16>(dev, SM_PORT).write(channel.slot() as u16);
        ethtool::attach(dev);
        field::<*const Ops>(dev, SM_OPS).write(&raw const OPS);
        field::<*mut usb::device>(dev, SM_PARENT).write(&raw mut (*intf).dev);
        field::<*const Bitrate>(dev, SM_PRIV + SM_RATES).write(RATES.as_ptr());
        field::<u32>(dev, SM_PRIV + SM_SUPPORTED).write(SM_LISTEN | SM_LOOP | SM_ONESHOT);
        field::<u32>(dev, SM_PRIV + SM_COUNT).write(RATES.len() as u32);
        field::<u32>(dev, SM_PRIV + SM_STATE).write(SM_STOPPED);
        netif_carrier_off(dev);
        let rc = register_candev(dev);
        if rc != 0 {
            ptr::drop_in_place(s);
            free_candev(dev);
            return Err(kernel::error::to_result(rc).err().unwrap_or(EIO));
        }
        Ok(dev)
    }
}

// SAFETY: USB core serializes these callbacks with probe/disconnect. The
// adapter mutex excludes polling and configuration across both ports.
pub(super) unsafe extern "C" fn pause(intf: *mut usb::usb_interface) -> i32 {
    // SAFETY: both registered netdevs remain allocated during this callback.
    unsafe {
        let dev = (*intf).dev.driver_data.cast();
        let s = state(dev);
        let mut io = (*s).io.lock();
        io.paused = true;
        for port in [dev, (*s).secondary] {
            if !port.is_null() {
                netif_device_detach(port);
            }
        }
        0
    }
}

pub(super) unsafe extern "C" fn resume(intf: *mut usb::usb_interface) -> i32 {
    // SAFETY: USB core restored the endpoints. Keep queues detached until
    // both profiles are ready. Discard frames queued before a reset.
    unsafe {
        let dev = (*intf).dev.driver_data.cast();
        let s = state(dev);
        let mut io = (*s).io.lock();
        if let Err(e) = io.resume() {
            pr_err!(
                "SM2 restore failed (errno {}), reconnect USB\n",
                e.to_errno()
            );
            return e.to_errno();
        }
        for port in [dev, (*s).secondary] {
            if !port.is_null() {
                let p = state(port);
                let head = (*p).head.load(Acquire);
                let tail = (*p).tail.swap(head, Release);
                count(port, SM_TX_DROP, head.wrapping_sub(tail));
                (*p).counters[ethtool::RESUMES].fetch_add(1, Relaxed);
                netif_device_attach(port);
            }
        }
        0
    }
}

pub(super) unsafe fn detach(intf: *mut usb::usb_interface) {
    // SAFETY: unregister closes the interface and waits for callbacks,
    // including stop which joins the worker, before storage is released.
    unsafe {
        let dev = (*intf).dev.driver_data.cast();
        (*intf).dev.driver_data = ptr::null_mut();
        let secondary = (*state(dev)).secondary;
        if !secondary.is_null() {
            release(secondary);
        }
        release(dev);
    }
}

unsafe fn release(dev: Dev) {
    // SAFETY: each registered device is unregistered exactly once. The last
    // private Arc releases the USB buffer after both workers have stopped.
    unsafe {
        unregister_candev(dev);
        ptr::drop_in_place(state(dev));
        free_candev(dev);
    }
}

unsafe extern "C" fn open(dev: Dev) -> i32 {
    // SAFETY: netdev lifecycle lock serializes open/stop. The new
    // kthread cannot access io until wake_up_process.
    unsafe {
        let rate = field::<u32>(dev, SM_PRIV + SM_BITRATE).read();
        let Some(rate) = RATES.into_iter().find(|r| *r as u32 == rate) else {
            return EINVAL.to_errno();
        };
        let mode = match field::<u32>(dev, SM_PRIV + SM_MODE).read() {
            0 => Mode::Normal,
            SM_LISTEN => Mode::ListenOnly,
            SM_LOOP => Mode::Loopback,
            SM_ONESHOT => Mode::OneShot,
            _ => return EINVAL.to_errno(),
        };
        let rc = open_candev(dev);
        if rc != 0 {
            return rc;
        }
        let s = state(dev);
        (*s).head.store(0, Relaxed);
        (*s).tail.store(0, Relaxed);
        match (*s).io.lock().start((*s).channel, rate, mode) {
            Ok(fw) => (*s).firmware.store(fw.0 as usize, Relaxed),
            Err(e) => {
                close_candev(dev);
                return e.to_errno();
            }
        }
        let task = kthread_create_on_node(Some(worker), dev.cast(), -1, c"sm2_can".as_ptr().cast());
        if task.addr() >= usize::MAX - 4094 {
            (*s).io.lock().stop((*s).channel);
            close_candev(dev);
            return task.addr() as i32;
        }
        // Suppress CAN core software echo when the controller supplies
        // loopback itself, or when silent mode disallows all TX.
        if matches!(mode, Mode::ListenOnly | Mode::Loopback) {
            let flags = field::<u32>(dev, SM_FLAGS);
            flags.write(flags.read() | SM_ECHO);
        }
        (*s).task = task;
        field::<u32>(dev, SM_PRIV + SM_STATE).write(SM_ACTIVE);
        netif_carrier_on(dev);
        netif_tx_wake_queue(field::<*mut netdev_queue>(dev, SM_QUEUE).read());
        wake_up_process(task);
        0
    }
}

unsafe extern "C" fn stop(dev: Dev) -> i32 {
    // SAFETY: queue is quiesced by net core. Join before touching io.
    unsafe {
        let s = state(dev);
        kthread_stop((*s).task);
        let flags = field::<u32>(dev, SM_FLAGS);
        flags.write(flags.read() & !SM_ECHO);
        netif_tx_stop_all_queues(dev);
        netif_carrier_off(dev);
        field::<u32>(dev, SM_PRIV + SM_STATE).write(SM_STOPPED);
        count(
            dev,
            SM_TX_DROP,
            (*s).head
                .load(Relaxed)
                .wrapping_sub((*s).tail.load(Relaxed)),
        );
        (*s).io.lock().stop((*s).channel);
        close_candev(dev);
        0
    }
}

unsafe extern "C" fn xmit(skb: *mut sk_buff, dev: Dev) -> i32 {
    // SAFETY: single TX queue lock serializes producers. Only this callback
    // writes slots and only the worker releases them by advancing tail.
    unsafe {
        if can_dropped_invalid_skb(dev, skb) {
            return 0;
        }
        if field::<u32>(dev, SM_PRIV + SM_MODE).read() & SM_LISTEN != 0 {
            count(dev, SM_TX_DROP, 1);
            consume_skb(skb);
            return 0;
        }
        let f = field::<*const can_frame>(skb.cast(), SM_DATA)
            .read()
            .read_unaligned();
        let mask = if f.can_id & EFF != 0 {
            EFF | 0x1fff_ffff
        } else {
            0x7ff
        };
        if f.can_id & !(mask | RTR) != 0 || f.__bindgen_anon_1.len > 8 {
            count(dev, SM_TX_DROP, 1);
            consume_skb(skb);
            return 0;
        }
        let s = state(dev);
        let head = (*s).head.load(Relaxed);
        let used = head.wrapping_sub((*s).tail.load(Acquire));
        if used >= N {
            return SM_BUSY as i32;
        }
        (*s).slots[head % N].write(f);
        let next = head.wrapping_add(1);
        (*s).head.store(next, Release);
        if used == N - 1 {
            // Stop before returning the final slot to the core. Recheck
            // after the barrier in case the worker already woke the queue.
            netif_tx_stop_all_queues(dev);
            core::sync::atomic::fence(SeqCst);
            if next.wrapping_sub((*s).tail.load(Acquire)) < N {
                netif_tx_wake_queue(field::<*mut netdev_queue>(dev, SM_QUEUE).read());
            }
        }
        consume_skb(skb);
        0
    }
}

unsafe fn receive(dev: Dev, f: rx::Frame<'_>) {
    // SAFETY: alloc_can_skb supplies a writable, zeroed classic CAN frame.
    // The parser validated DLC. Ownership transfers to netif_rx.
    unsafe {
        let mut cf = ptr::null_mut();
        let skb = alloc_can_skb(dev, &mut cf);
        if skb.is_null() {
            count(dev, SM_RX_DROP, 1);
            return;
        }
        (*cf).can_id = f.id | if f.extended { EFF } else { 0 };
        (*cf).__bindgen_anon_1.len = f.dlc;
        if f.remote {
            (*cf).can_id |= RTR;
            (*cf).data = [0; 8];
        }
        (&mut (*cf).data)[..f.data.len()].copy_from_slice(f.data);
        if netif_rx(skb) == 0 {
            count(dev, SM_RX_PACKETS, 1);
            count(dev, SM_RX_BYTES, f.data.len());
        } else {
            count(dev, SM_RX_DROP, 1);
        }
    }
}

unsafe fn report_timeout(dev: Dev) {
    // SAFETY: worker holds a registered netdev. The CAN helper initializes
    // CAN_ERR_FLAG and DLC. netif_rx takes ownership of the skb.
    unsafe {
        let mut cf = ptr::null_mut();
        (*state(dev)).counters[ethtool::TIMEOUT].fetch_add(1, Relaxed);
        let skb = alloc_can_err_skb(dev, &mut cf);
        if skb.is_null() {
            count(dev, SM_RX_DROP, 1);
        } else {
            (*cf).can_id |= SM_TX_TIMEOUT;
            if netif_rx(skb) != 0 {
                count(dev, SM_RX_DROP, 1);
            }
        }
    }
}

// SAFETY: only the worker calls this with its live, registered netdev.
// Never infer CAN_ERR_ACK, CAN_ERR_BUSOFF or TEC/REC from a USB failure.
unsafe fn fail(dev: Dev, error: Error, inflight: usize, stalled: bool, awaiting: bool) {
    // SAFETY: stop joins this thread before releasing the netdev.
    unsafe {
        let gone = error == ESHUTDOWN || error == ENODEV;
        let timeout = stalled || (inflight != 0 && error == ETIMEDOUT);
        if !gone {
            pr_err!(
                "SM2 poll failed (errno {}, TX batch {}, stalled {}), cycle interface down/up\n",
                error.to_errno(),
                inflight,
                stalled
            );
            if !timeout && (awaiting || inflight == 0) {
                count(dev, SM_RX_ERRORS, 1);
            }
        }
        // In-flight frames have unknown delivery. Never replay them. Frames
        // still in the ring are counted separately as drops on ndo_stop.
        count(dev, SM_TX_ERRORS, inflight + usize::from(stalled));
        if timeout {
            report_timeout(dev);
        }
        field::<u32>(dev, SM_PRIV + SM_STATE).write_volatile(SM_STOPPED);
        netif_carrier_off(dev);
        netif_tx_stop_all_queues(dev);
        while !kthread_should_stop() {
            usleep_range_state(10000, 20000, 2);
        }
    }
}

unsafe extern "C" fn worker(arg: *mut c_void) -> i32 {
    // SAFETY: one consumer per TX ring. The shared mutex covers the entire
    // USB exchange and decoding, never the error wait or idle sleep.
    // Acquire pairs with producer publication. Copy before releasing slots.
    unsafe {
        let dev = arg.cast();
        let s = state(dev);
        let mut limit = MAX_TX;
        let mut single =
            crate::watchdog::SingleTx::new(crate::module_parameters::single_tx_ms.value());
        let mut watchdog = crate::watchdog::Watchdog::default();
        let mut generation = 0;
        let mut last_recovery = None;
        while !kthread_should_stop() {
            let mut io = (*s).io.lock();
            if io.paused {
                drop(io);
                usleep_range_state(10000, 20000, 2);
                continue;
            }
            if generation != io.generation {
                generation = io.generation;
                limit = MAX_TX;
                single =
                    crate::watchdog::SingleTx::new(crate::module_parameters::single_tx_ms.value());
                watchdog = crate::watchdog::Watchdog::default();
            }
            let tail = (*s).tail.load(Relaxed);
            let pending = (*s).head.load(Acquire).wrapping_sub(tail);
            let n = pending.min(limit);
            let mut batch = TxBatch::default();
            let mut bytes = 0;
            for i in 0..n {
                let f = (*s).slots[tail.wrapping_add(i) % N].assume_init_read();
                let len = f.__bindgen_anon_1.len as usize;
                let id = f.can_id & !(EFF | RTR);
                let extended = f.can_id & EFF != 0;
                if f.can_id & RTR != 0 {
                    let _ = batch.push_remote(id, extended, len as u8);
                } else {
                    let _ = batch.push(id, extended, &f.data[..len]);
                    bytes += len;
                }
            }
            if n > 0 {
                (*s).tail.store(tail.wrapping_add(n), Release);
                core::sync::atomic::fence(SeqCst);
                netif_tx_wake_queue(field::<*mut netdev_queue>(dev, SM_QUEUE).read());
            }
            (*s).counters[ethtool::POLLS].fetch_add(1, Relaxed);
            if n > 0 {
                (*s).counters[ethtool::TX_BATCHES].fetch_add(1, Relaxed);
            }
            let reply = io
                .command(0x1c, batch.for_channel((*s).channel))
                .and_then(|b| {
                    rx::poll(b).map_err(|why| {
                        pr_err!(
                            "SM2 invalid 0x1c reply: {:?}, {} bytes, prefix {:02x?}\n",
                            why,
                            b.len(),
                            &b[..b.len().min(4)]
                        );
                        EBADMSG
                    })
                })
                .map(|(hint, frames)| {
                    let mut received = false;
                    for f in frames {
                        receive(dev, f);
                        received = true;
                    }
                    (hint, received)
                });
            let awaiting = io.awaiting_reply;
            let (hint, received) = match reply {
                Ok(pair) => pair,
                Err(e) => {
                    (*s).counters[ethtool::FAILURES].fetch_add(1, Relaxed);
                    let now = ktime_get();
                    let transient = e == ETIMEDOUT || e == EREMOTEIO || e == EBADMSG;
                    if transient
                        && !kthread_should_stop()
                        && last_recovery.is_none_or(|t| now.saturating_sub(t) >= 1_000_000_000)
                        && io.resync().is_ok()
                    {
                        last_recovery = Some(now);
                        (*s).counters[ethtool::RESYNCS].fetch_add(1, Relaxed);
                        count(dev, SM_RX_ERRORS, 1);
                        count(dev, SM_TX_ERRORS, n);
                        if n != 0 && e == ETIMEDOUT {
                            report_timeout(dev);
                        }
                        // Refresh queue occupancy without sending new TX data.
                        limit = 0;
                        watchdog = crate::watchdog::Watchdog::default();
                        single = crate::watchdog::SingleTx::new(
                            crate::module_parameters::single_tx_ms.value(),
                        );
                        continue;
                    }
                    drop(io);
                    fail(dev, e, n, false, awaiting);
                    break;
                }
            };
            drop(io);
            limit = hint.next_tx_limit();
            count(dev, SM_TX_PACKETS, n);
            count(dev, SM_TX_BYTES, bytes);
            if single.timeout(n, hint.pending, received, || ktime_get()) {
                // A late frame may still arrive. Keep polling without replay.
                count(dev, SM_TX_ERRORS, 1);
                report_timeout(dev);
            }
            if watchdog.expired(pending > 0 && n == 0 && limit == 0, || ktime_get()) {
                pr_err!(
                    "SM2 TX blocked for 1s, USB queue {}/{}\n",
                    hint.available,
                    hint.pending
                );
                fail(dev, ETIMEDOUT, 0, true, false);
                break;
            }
            if n == 0 && !received {
                usleep_range_state(100, 250, 2);
            }
        }
        0
    }
}
