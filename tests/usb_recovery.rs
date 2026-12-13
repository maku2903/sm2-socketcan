//! Exercise the real kernel transport with scripted synchronous USB completions.
extern crate self as kernel;
macro_rules! usb_log { ($($arg:tt)*) => { eprint!($($arg)*) }; }
use profile::{Bitrate, Channel, Mode};
use sm2_pro_socketcan::{self as protocol, profile, rx};
use std::cell::RefCell;
pub(crate) use usb_log;
#[path = "../kernel/transport.rs"]
mod transport;

mod prelude {
    pub(crate) use super::{usb_log as pr_err, usb_log as pr_info, usb_log as pr_warn};
    #[derive(Debug, PartialEq, Eq, Clone, Copy)]
    pub(crate) struct Error(pub i32);
    impl Error {
        pub fn to_errno(self) -> i32 {
            self.0
        }
    }
    pub(crate) type Result<T = ()> = std::result::Result<T, Error>;
    pub(crate) const ESHUTDOWN: Error = Error(-108);
    pub(crate) const ENODEV: Error = Error(-19);
    pub(crate) const ENOENT: Error = Error(-2);
    pub(crate) const EINVAL: Error = Error(-22);
    pub(crate) const EIO: Error = Error(-5);
    pub(crate) const EREMOTEIO: Error = Error(-121);
    pub(crate) const EBADMSG: Error = Error(-74);
    pub(crate) const EPROTO: Error = Error(-71);
    pub(crate) const EOPNOTSUPP: Error = Error(-95);
    pub(crate) const EBUSY: Error = Error(-16);
    pub(crate) const GFP_KERNEL: u32 = 0;
    pub(crate) struct KVec<T>(Vec<T>);
    impl KVec<u8> {
        pub fn new() -> Self {
            Self(Vec::new())
        }
        pub fn resize(&mut self, n: usize, value: u8, _: u32) -> Result {
            self.0.resize(n, value);
            Ok(())
        }
    }
    impl std::ops::Deref for KVec<u8> {
        type Target = [u8];
        fn deref(&self) -> &[u8] {
            &self.0
        }
    }
    impl std::ops::DerefMut for KVec<u8> {
        fn deref_mut(&mut self) -> &mut [u8] {
            &mut self.0
        }
    }
}
mod error {
    use super::prelude::*;
    pub(crate) fn to_result(rc: i32) -> Result {
        if rc < 0 { Err(Error(rc)) } else { Ok(()) }
    }
}
#[derive(Default)]
struct Bus {
    sent: Vec<(u8, Vec<u8>)>,
    replies: std::collections::VecDeque<Vec<u8>>,
    timeout: bool,
    bad_fw: bool,
}
thread_local! { static BUS:RefCell<Bus> = RefCell::default(); }
mod ffi {
    use super::*;
    #[allow(non_camel_case_types)]
    pub(crate) type usb_device = ();
    pub(crate) unsafe fn usb_bulk_msg(
        _: *mut usb_device,
        pipe: u32,
        data: *mut u8,
        len: i32,
        actual: *mut i32,
        _: i32,
    ) -> i32 {
        BUS.with_borrow_mut(|bus| {
            let buf = unsafe { std::slice::from_raw_parts_mut(data, len as usize) };
            if pipe & 128 == 0 {
                let (p, tail) = protocol::decode(buf).unwrap();
                assert!(tail.is_empty());
                bus.sent.push((p.tag, p.payload.to_vec()));
                let payload = match p.tag {
                    0x86 => p.payload,
                    0x83 => {
                        let mut info = [0; 18];
                        if !bus.bad_fw {
                            info[12..14].copy_from_slice(&0x976u16.to_le_bytes());
                        }
                        bus.replies
                            .push_back([protocol::header(0, 18).as_slice(), &info].concat());
                        unsafe { *actual = len };
                        return 0;
                    }
                    0x1c => &[0x80, 2, 0, 0],
                    _ => &[],
                };
                bus.replies.push_back(
                    [
                        protocol::header(0, payload.len() as u16).as_slice(),
                        payload,
                    ]
                    .concat(),
                );
                unsafe { *actual = len };
            } else {
                if std::mem::take(&mut bus.timeout) {
                    return -110;
                }
                let msg = bus.replies.pop_front().unwrap();
                buf[..msg.len()].copy_from_slice(&msg);
                unsafe { *actual = msg.len() as i32 };
            }
            0
        })
    }
}
fn open() -> transport::Transport {
    BUS.with_borrow_mut(|bus| *bus = Bus::default());
    let mut io = transport::Transport::new(std::ptr::null_mut(), 1);
    io.start(Channel::Can1, Bitrate::K500, Mode::Normal)
        .unwrap();
    io
}
#[test]
fn late_reply_does_not_replay_tx() {
    for late in [true, false] {
        let mut io = open();
        let mut batch = protocol::TxBatch::default();
        batch.push(0x321, false, &[1, 2]).unwrap();
        BUS.with_borrow_mut(|b| b.timeout = true);
        assert_eq!(io.command(0x1c, batch.payload()), Err(prelude::Error(-110)));
        assert_eq!(io.command(0x1c, &[5, 0, 0]), Err(prelude::EIO));
        if !late {
            BUS.with_borrow_mut(|b| b.replies.clear());
        }
        io.resync().unwrap();
        assert_eq!(io.command(0x1c, &[4, 0, 0]).unwrap(), [0x80, 2, 0, 0]);
        BUS.with_borrow(|b| {
            assert!(b.replies.is_empty());
            assert_eq!(
                b.sent
                    .iter()
                    .filter(|(cmd, data)| *cmd == 0x1c && data.len() > 3)
                    .count(),
                1
            );
        });
    }
}
#[test]
fn invalid_reply_keeps_peer_blocked() {
    let mut io = open();
    BUS.with_borrow_mut(|b| b.replies.push_back(protocol::header(0, 0).to_vec()));
    assert_eq!(io.resync(), Err(prelude::EBADMSG));
    assert_eq!(io.command(0x1c, &[5, 0, 0]), Err(prelude::EIO));
}
#[test]
fn restore_profiles_and_close_while_paused() {
    let mut io = open();
    io.start(Channel::Can3, Bitrate::K250, Mode::Loopback)
        .unwrap();
    io.paused = true;
    BUS.with_borrow_mut(|b| b.sent.clear());
    io.resume().unwrap();
    assert!(!io.paused);
    BUS.with_borrow_mut(|b| {
        let p = &b.sent.iter().rev().find(|(cmd, _)| *cmd == 0x51).unwrap().1;
        assert_eq!(&p[..4], &[1, 0, 6, 2]);
        assert_eq!(&p[4..8], &250000u32.to_le_bytes());
        assert!(b.sent.iter().all(|(cmd, _)| *cmd != 0x1c));
        b.sent.clear();
    });
    io.paused = true;
    io.stop(Channel::Can3);
    io.resume().unwrap();
    BUS.with_borrow(|b| assert!(b.sent.iter().all(|(cmd, p)| *cmd != 0x51 || p[0] == 0)));
    io.paused = true;
    BUS.with_borrow_mut(|b| b.bad_fw = true);
    assert_eq!(io.resume(), Err(prelude::EOPNOTSUPP));
    assert!(io.paused);
}

#[test]
fn delayed_error_status_also_blocks_the_peer() {
    let mut io = open();
    BUS.with_borrow_mut(|b| b.replies.push_back(protocol::header(0x19, 0).to_vec()));
    assert_eq!(io.resync(), Err(prelude::EPROTO));
    assert_eq!(io.command(0x1c, &[5, 0, 0]), Err(prelude::EIO));
}
