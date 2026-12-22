//! 10-bit SDR color on a TV: which formats a stream offers for it and what the player is told. The
//! decision is nightjar-core's (`color::offer`), as on the other clients. The TV's decoder takes
//! HEVC and AV1 Main10 for HDR10 already, and a stream without HDR metadata stays SDR.

use nightjar_core::color::{self, Notice, Offer, Refusal, SDR10_FORMATS, Wants};
use nightjar_desktop_config::strings::{tr, trf};

/// `base` with the 10-bit formats that `wanted` adds. `hdr`: HDR is on for this stream, which is
/// 10-bit already. `host_scm` is the PC's codec support.
pub fn offer(base: u32, wanted: bool, hdr: bool, host_scm: u32) -> Offer {
    let wants = Wants {
        sdr10: wanted,
        hdr,
        ..Wants::default()
    };
    color::offer(base, wants, SDR10_FORMATS, "", host_scm)
}

/// Why the stream that `offer` was made for and that streams `negotiated` is 8-bit although the
/// player asked for 10-bit SDR; None when it is not, or nobody asked.
pub fn notice(offer: &Offer, negotiated: u32) -> Option<String> {
    color::notices(offer, negotiated)
        .into_iter()
        .find_map(|notice| match notice {
            // H.264 has no 10-bit format at all, which the offer lays at the decoder's door.
            Notice::Sdr10Unavailable(Refusal::Host | Refusal::Decoder(_)) => Some(trf(
                "10-bit SDR isn’t used, so the stream is 8-bit: {}",
                &[&tr("the PC doesn’t encode it for this codec.")],
            )),
            Notice::Sdr10NotAccepted => {
                Some(tr("This PC didn’t accept 10-bit, so the stream is 8-bit.").to_owned())
            }
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightjar_core::sdp::*;

    const PC: u32 = SCM_H264 | SCM_HEVC | SCM_HEVC_MAIN10 | SCM_AV1_MAIN8;
    const AUTO: u32 = VIDEO_FORMAT_H264 | VIDEO_FORMAT_H265;

    #[test]
    fn ten_bit_is_offered_only_when_asked_and_without_hdr() {
        let on = offer(AUTO, true, false, PC);
        assert!(on.sdr10.is_ok());
        assert_eq!(on.formats, AUTO | VIDEO_FORMAT_H265_MAIN10);
        assert_eq!(notice(&on, VIDEO_FORMAT_H265_MAIN10), None);
        let off = offer(AUTO, false, false, PC);
        assert_eq!((off.formats, notice(&off, VIDEO_FORMAT_H265)), (AUTO, None));
        let hdr = AUTO | VIDEO_FORMAT_H265_MAIN10;
        let with_hdr = offer(hdr, true, true, PC);
        assert!(with_hdr.sdr10.is_err());
        assert_eq!(with_hdr.formats, hdr);
        assert_eq!(notice(&with_hdr, VIDEO_FORMAT_H265_MAIN10), None);
    }

    #[test]
    fn an_eight_bit_stream_says_why() {
        // This PC has AV1 in 8 bits only.
        let av1 = offer(VIDEO_FORMAT_AV1_MAIN8, true, false, PC);
        assert_eq!(av1.formats, VIDEO_FORMAT_AV1_MAIN8);
        assert!(notice(&av1, VIDEO_FORMAT_AV1_MAIN8).is_some());
        // H.264 has no 10-bit format, whatever the PC encodes.
        let h264 = offer(VIDEO_FORMAT_H264, true, false, PC);
        assert_eq!(h264.formats, VIDEO_FORMAT_H264);
        assert!(notice(&h264, VIDEO_FORMAT_H264).is_some());
        // The PC took 8-bit all the same.
        let refused = offer(AUTO, true, false, PC);
        assert!(notice(&refused, VIDEO_FORMAT_H265).is_some());
    }
}
