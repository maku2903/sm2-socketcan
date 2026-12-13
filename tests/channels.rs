use sm2_pro_socketcan::{
    TxBatch,
    profile::{Bitrate, Channel, Mode},
};

#[test]
fn secondary_routes_are_exclusive() {
    assert_eq!(Channel::secondary(0), Ok(None));
    assert_eq!(Channel::secondary(2), Ok(Some(Channel::Can2)));
    assert_eq!(Channel::secondary(3), Ok(Some(Channel::Can3)));
    for invalid in [1, 4, 5, 6, u32::MAX] {
        assert!(Channel::secondary(invalid).is_err());
    }
}

#[test]
fn profiles_and_resets_never_touch_the_peer() {
    for (channel, tag, offset, selector, clear) in [
        (Channel::Can1, 0x50, 0, 1, 0x30),
        (Channel::Can2, 0x51, 114, 2, 0xc0),
        (Channel::Can3, 0x51, 114, 6, 0xc0),
    ] {
        for mode in [
            Mode::Normal,
            Mode::Loopback,
            Mode::ListenOnly,
            Mode::OneShot,
        ] {
            for rate in [Bitrate::K125, Bitrate::K250, Bitrate::K500, Bitrate::M1] {
                let mut log = Vec::new();
                let mut send = |cmd, data: &[u8]| {
                    log.push((cmd, data.to_vec()));
                    Ok::<_, ()>(())
                };
                channel.enable(rate, mode, &mut send).unwrap();
                channel.disable(&mut send).unwrap();
                let profile = |mut bytes: Vec<u8>| {
                    bytes[116] = selector;
                    bytes[117] = mode as u8;
                    (tag, bytes[offset..].to_vec())
                };
                assert_eq!(
                    log,
                    [
                        profile(rate.config().to_vec()),
                        (0x52, vec![clear]),
                        profile(rate.pass_all().to_vec()),
                        profile(rate.mixed_filter().to_vec()),
                        (0x52, vec![clear & 0x50]),
                        (tag, vec![0; 284 - offset])
                    ]
                );
            }
        }
    }
}

#[test]
fn slot_bit_in_empty_data_and_remote_batches() {
    let mut batch = TxBatch::default();
    assert_eq!(batch.for_channel(Channel::Can2), [5, 0x3b, 1]);
    batch.push(0x123, false, &[1, 2]).unwrap();
    batch.push_remote(0x12345, true, 8).unwrap();
    let a = batch.for_channel(Channel::Can1).to_vec();
    let b = batch.for_channel(Channel::Can3);
    assert_eq!((a[0], b[0]), (6, 7));
    assert_eq!(a[1..], b[1..]);
}
