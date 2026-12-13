#![no_std]
pub mod profile;
mod protocol;
pub mod rx;
pub use protocol::*;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn length_and_wrap() {
        assert_eq!(header(0xfe, 0x0123), [0xfe, 0x23, 1, 0x77]);
    }
    #[test]
    fn fragmented_and_concatenated() {
        let data = [1, 2, 0, 0x58, 0xaa, 0xbb, 0, 0, 0, 0x55];
        for end in 0..6 {
            assert_eq!(decode(&data[..end]), Err(DecodeError::Incomplete));
        }
        let (packet, rest) = decode(&data).unwrap();
        assert_eq!(
            packet,
            Packet {
                tag: 1,
                payload: &[0xaa, 0xbb]
            }
        );
        assert_eq!(
            decode(rest),
            Ok((
                Packet {
                    tag: 0,
                    payload: &[]
                },
                &[][..]
            ))
        );
    }
    #[test]
    fn invalid_checksum() {
        assert_eq!(decode(&[0, 0, 0, 0]), Err(DecodeError::BadChecksum));
    }
}
