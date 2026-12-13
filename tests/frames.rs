use sm2_pro_socketcan::{EFF, RTR, rx::poll, tx_data};

#[test]
fn classic_dlc_and_rtr() {
    for (id, extended) in [(0, false), (0x7ff, false), (1, true), (0x1fffffff, true)] {
        for dlc in 0..=8 {
            let mut wire = [0; 17];
            wire[..4].copy_from_slice(&[0x80, 2, 0, 0]);
            let mut buf = [0; 16];
            let data = &[0xab; 8][..dlc];
            let tx = tx_data(id, extended, data, &mut buf).unwrap();
            wire[4..].copy_from_slice(&tx[3..]);
            assert_eq!(wire[7] & 0x80 != 0, extended);
            for remote in [false, true] {
                if remote {
                    wire[7] |= (RTR >> 24) as u8;
                    wire[9..].fill(0xff);
                }
                let f = poll(&wire).unwrap().1.next().unwrap();
                assert_eq!((f.id, f.extended, f.remote), (id, extended, remote));
                assert_eq!(f.dlc as usize, dlc);
                assert_eq!(f.data, if remote { &[][..] } else { data });
            }
        }
    }
}

#[test]
fn reject_bad_records_before_delivery() {
    let mut wire = [0; 30];
    wire[0] = 1;
    assert!(poll(&wire[..29]).is_err());
    for id in [0x800u32, EFF | (1 << 29)] {
        wire[17..21].copy_from_slice(&id.to_le_bytes());
        assert!(poll(&wire).is_err());
    }
    wire[17..21].fill(0);
    wire[21] = 9;
    assert!(poll(&wire).is_err());
}
