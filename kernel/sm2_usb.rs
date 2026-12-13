// SPDX-License-Identifier: (GPL-2.0-only OR MIT)
//! SM2 Pro classic CAN interface.
use kernel::{bindings as usb, prelude::*};
mod can;
#[path = "../src/profile.rs"]
pub mod profile;
#[path = "../src/protocol.rs"]
#[allow(missing_docs)]
pub mod protocol;
#[path = "../src/rx.rs"]
#[allow(missing_docs)]
pub mod rx;
mod transport;
mod watchdog;
pub use protocol::{EFF, MAX_TX, RTR};
#[allow(
    dead_code,
    unreachable_pub,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    missing_docs,
    unsafe_op_in_unsafe_fn,
    clippy::all
)]
mod ffi {
    include!("layout.rs");
}

module! {
    type: Sm2,
    name: "sm2_usb",
    authors: ["SM2 Pro SocketCAN contributors"],
    description: "SM2 Pro classic SocketCAN",
    license: "Dual MIT/GPL",
    alias: ["usb:v20A2p0001d*dc*dsc*dp*icFFisc00ip00in00"],
    params: {
        experimental_can: u32 {
            default: 0,
            description: "Second interface: 0 off, 2 CAN2, 3 CAN3 (experimental, not tested on physical bus)",
        },
        single_tx_ms: u32 {
            default: 10,
            description: "Isolated pending TX quiet interval in ms (10, 20 or 1000)",
        },
    },
}

struct Sm2;

// SAFETY: Linux USB driver descriptors support zero initialization. The module
// owns stable storage for the entire registration lifetime. No Rust references
// to DRIVER are created while USB core may mutate it.
static mut DRIVER: usb::usb_driver = unsafe { core::mem::zeroed() };
// SAFETY: A zero ID terminates the USB match table.
static IDS: [usb::usb_device_id; 2] = {
    let end: usb::usb_device_id = unsafe { core::mem::zeroed() };
    let mut id = end;
    id.match_flags = 3; // USB_DEVICE_ID_MATCH_VENDOR | USB_DEVICE_ID_MATCH_PRODUCT
    id.idVendor = profile::VID;
    id.idProduct = profile::PID;
    [id, end]
};

unsafe extern "C" fn probe(intf: *mut usb::usb_interface, _id: *const usb::usb_device_id) -> i32 {
    // SAFETY: USB core holds the interface and current alternate setting
    // stable during probe and the device alive through disconnect.
    let alt = unsafe { (*intf).cur_altsetting };
    if alt.is_null() {
        return ENODEV.to_errno();
    }
    // SAFETY: alt is the current descriptor and is non-null.
    let (number, count, eps) = unsafe {
        (
            (*alt).desc.bInterfaceNumber,
            (*alt).desc.bNumEndpoints,
            (*alt).endpoint,
        )
    };
    if number != profile::INTERFACE || count != 2 || eps.is_null() {
        return ENODEV.to_errno();
    }
    let mut seen = 0;
    for i in 0..2 {
        // SAFETY: USB core allocated one endpoint for each parsed descriptor.
        let ep = unsafe { &(*eps.add(i)).desc };
        if ep.bmAttributes & 3 != 2 || u16::from_le(ep.wMaxPacketSize) != 64 {
            return ENODEV.to_errno();
        }
        seen |= match ep.bEndpointAddress {
            profile::BULK_IN => 1,
            profile::BULK_OUT => 2,
            _ => return ENODEV.to_errno(),
        };
    }
    if seen != 3 {
        return ENODEV.to_errno();
    }
    // SAFETY: only called for a matching, live USB interface.
    unsafe { can::attach(intf) }
}

unsafe extern "C" fn disconnect(intf: *mut usb::usb_interface) {
    // SAFETY: paired with a successful probe by USB core.
    unsafe { can::detach(intf) }
}

unsafe extern "C" fn suspend(intf: *mut usb::usb_interface, _: usb::pm_message_t) -> i32 {
    // SAFETY: USB core serializes PM and removal callbacks.
    unsafe { can::pause(intf) }
}

impl kernel::Module for Sm2 {
    fn init(module: &'static ThisModule) -> Result<Self> {
        if !matches!(module_parameters::single_tx_ms.value(), 10 | 20 | 1000) {
            return Err(EINVAL);
        }
        match profile::Channel::secondary(module_parameters::experimental_can.value()) {
            Err(_) => return Err(EINVAL),
            Ok(Some(route)) => pr_warn!(
                "SM2 {:?}: experimental, not tested on physical bus\n",
                route
            ),
            Ok(None) => {}
        }
        // SAFETY: init runs once before publication. IDs, callbacks and name
        // live until deregistration in Drop. USB core initializes private fields.
        let rc = unsafe {
            can::init_ops();
            DRIVER.name = c"sm2_usb".as_ptr().cast();
            DRIVER.id_table = IDS.as_ptr();
            DRIVER.probe = Some(probe);
            DRIVER.disconnect = Some(disconnect);
            DRIVER.suspend = Some(suspend);
            DRIVER.resume = Some(can::resume);
            DRIVER.reset_resume = Some(can::resume);
            DRIVER.pre_reset = Some(can::pause);
            DRIVER.post_reset = Some(can::resume);
            usb::usb_register_driver(&raw mut DRIVER, module.as_ptr(), c"sm2_usb".as_ptr().cast())
        };
        kernel::error::to_result(rc)?;
        Ok(Self)
    }
}
impl Drop for Sm2 {
    fn drop(&mut self) {
        // SAFETY: only a successful registration can construct Sm2.
        unsafe { usb::usb_deregister(&raw mut DRIVER) }
    }
}
