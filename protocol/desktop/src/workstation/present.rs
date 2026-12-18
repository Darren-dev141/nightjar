//! SDL3 multi-window video sink (`SdlWorkVideoSink`) for Nightjar Desktop
//! Workstation Mode.
//!
//! Wraps [`DecodingWorkVideoSink`] (H.264 / HEVC / AV1 per-surface software
//! decode) and flushes decoded frames or immediate opaque-black clears onto
//! every SDL3 window owned by [`MultiWindowManager`].

use nightjar_core::video::Frame;
use nightjar_core::work_video::Track;
use nightjar_desktop_media::workstation::video::{
    DecodedWorkFrame, DecodingWorkVideoSink, NoopVideoSink, WorkVideoSink,
};
use nightjar_policy::workstation::windows::SurfaceKey;

use super::windows::{MultiWindowManager, NativeWindowBackend};

/// Extension of [`WorkVideoSink`] that renders decoded pixels onto `MultiWindowManager`
/// BEFORE returning `true`, guaranteeing presentation receipts are recorded only after
/// actual native frame presentation (B1).
pub trait WindowedWorkVideoSink: WorkVideoSink {
    fn present_frame_to_windows<B: NativeWindowBackend>(
        &mut self,
        surface: SurfaceKey,
        track: Track,
        frame: &Frame,
        windows: &mut MultiWindowManager<B>,
    ) -> bool;
}

impl WindowedWorkVideoSink for SdlWorkVideoSink {
    fn present_frame_to_windows<B: NativeWindowBackend>(
        &mut self,
        surface: SurfaceKey,
        track: Track,
        frame: &Frame,
        windows: &mut MultiWindowManager<B>,
    ) -> bool {
        if !self.decoder.present_frame(surface, track, frame) {
            return false;
        }
        let presented = self
            .decoder
            .decoded_frame(surface)
            .is_some_and(|decoded| windows.present_decoded_frame(surface, decoded));
        // Consume dirty marker for this surface whether render succeeded or failed so we
        // never falsely defer presentation past `video.present`'s receipt decision.
        let dirty = self.decoder.take_dirty_surfaces();
        let _ = dirty;
        presented
    }
}

impl WindowedWorkVideoSink for NoopVideoSink {
    fn present_frame_to_windows<B: NativeWindowBackend>(
        &mut self,
        surface: SurfaceKey,
        track: Track,
        frame: &Frame,
        windows: &mut MultiWindowManager<B>,
    ) -> bool {
        if !windows.descriptor(surface).is_some_and(|d| d.visible) {
            return false;
        }
        self.present_frame(surface, track, frame)
    }
}

/// Live desktop [`WorkVideoSink`] decoding incoming H.264 / HEVC / AV1 frames
/// and presenting or wiping them on [`MultiWindowManager`] SDL3 windows.
#[derive(Default)]
pub struct SdlWorkVideoSink {
    decoder: DecodingWorkVideoSink,
}

#[allow(dead_code)]
impl SdlWorkVideoSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn inner(&self) -> &DecodingWorkVideoSink {
        &self.decoder
    }

    pub fn inner_mut(&mut self) -> &mut DecodingWorkVideoSink {
        &mut self.decoder
    }

    pub fn decoded_frame(&self, surface: SurfaceKey) -> Option<&DecodedWorkFrame> {
        self.decoder.decoded_frame(surface)
    }

    pub fn decoded_surface_count(&self) -> usize {
        self.decoder.decoded_surface_count()
    }

    pub fn active_decoder_count(&self) -> usize {
        self.decoder.active_decoder_count()
    }

    pub fn presented_count(&self) -> u64 {
        self.decoder.presented_count()
    }

    pub fn decode_failure_count(&self) -> u64 {
        self.decoder.decode_failure_count()
    }

    pub fn clear_count(&self) -> u64 {
        self.decoder.clear_count()
    }

    /// Flushes all pending window clears (opaque black + GPU texture drop) and
    /// uploads all newly decoded frames onto `windows`. Returns the number of
    /// surfaces presented.
    pub fn flush_to_windows<B: NativeWindowBackend>(
        &mut self,
        windows: &mut MultiWindowManager<B>,
    ) -> usize {
        let (clear_all, cleared) = self.decoder.take_pending_clears();
        if clear_all {
            windows.clear_all_frames();
        } else {
            for surface in cleared {
                windows.clear_surface_frame(surface);
            }
        }

        let dirty = self.decoder.take_dirty_surfaces();
        let mut presented = 0;
        for surface in dirty {
            if let Some(frame) = self.decoder.decoded_frame(surface)
                && windows.present_decoded_frame(surface, frame)
            {
                presented += 1;
            }
        }
        presented
    }
}

impl WorkVideoSink for SdlWorkVideoSink {
    fn present_frame(&mut self, surface: SurfaceKey, track: Track, frame: &Frame) -> bool {
        self.decoder.present_frame(surface, track, frame)
    }

    fn clear_surface(&mut self, surface: SurfaceKey) {
        self.decoder.clear_surface(surface);
    }

    fn clear_all(&mut self) {
        self.decoder.clear_all();
    }
}

impl Drop for SdlWorkVideoSink {
    fn drop(&mut self) {
        self.decoder.clear_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workstation::windows::test_backend::FakeWindowBackend;
    use nightjar_desktop_ui::ui::work::PresentationMode;
    use nightjar_policy::workstation::{
        AttachmentResponse, AttachmentResult, FrameStamp, PresentationId, Role, Scope, WorkOffer,
        windows::{
            Incarnation, Rect, Surface, SurfaceKind, SurfaceSnapshot, WindowController, WindowId,
        },
    };

    fn setup_manager() -> (
        WindowController,
        MultiWindowManager<FakeWindowBackend>,
        SurfaceKey,
    ) {
        let mut controller = WindowController::new();
        controller.negotiate(WorkOffer::Compatible);
        let scope = Scope {
            presentation: PresentationId::new(1),
            role: Role::Control,
        };
        let req = controller.begin_attach(scope).unwrap().request;
        controller
            .receive_attachment(AttachmentResponse {
                request: req.request,
                selection_revision: req.selection_revision,
                result: AttachmentResult::Affirmative {
                    generation: 4,
                    isolation_verified: true,
                    scope,
                },
            })
            .unwrap();
        let stamp = FrameStamp {
            generation: 4,
            selection_revision: req.selection_revision,
            presentation: scope.presentation,
        };
        let key = SurfaceKey::new(WindowId::new(10), Incarnation::new(1));
        let mut manager = MultiWindowManager::new(FakeWindowBackend::default());
        manager.set_presentation_mode(PresentationMode::AppWindows);
        manager
            .reconcile_snapshot(
                &mut controller,
                SurfaceSnapshot {
                    stamp,
                    revision: 1,
                    surfaces: vec![Surface {
                        key,
                        kind: SurfaceKind::Application,
                        parent: None,
                        modal: false,
                        bounds: Rect {
                            x: 0,
                            y: 0,
                            width: 640,
                            height: 360,
                        },
                        scale_pct: 100,
                    }],
                    focused: Some(key),
                },
            )
            .unwrap();
        (controller, manager, key)
    }

    #[test]
    fn sdl_sink_decodes_uploads_and_wipes_window_immediately_on_clear() {
        let (_controller, mut manager, key) = setup_manager();
        let mut sink = SdlWorkVideoSink::new();
        let track = Track {
            window: key.window.raw(),
            incarnation: key.incarnation.raw(),
            base: 1,
            x: 0,
            y: 0,
            width: 256,
            height: 256,
            scale_pct: 100,
            video_width: 256,
            video_height: 256,
            format: 0x0100, // HEVC
            colorspace: 1,
            hdr: false,
            packing: 0,
            full_range: false,
        };
        let hevc = include_bytes!("../../../desktop-media/tests/fixtures/hevc-420-8.bin");
        assert!(sink.inner_mut().decode_bitstream(key, track, 7, true, hevc));
        assert_eq!(sink.flush_to_windows(&mut manager), 1);

        let handle = manager.handle_for(key).unwrap();
        let win = manager.backend().windows.get(&handle).unwrap();
        assert_eq!(win.presented_frames.len(), 1);
        assert_eq!(win.presented_frames[0].2, 7);
        assert!(!manager.descriptor(key).unwrap().frame_cleared);

        // Clearing the sink immediately zeroes buffers and clears the managed window on flush.
        sink.clear_all();
        assert_eq!(sink.decoded_surface_count(), 0);
        assert_eq!(sink.active_decoder_count(), 0);
        assert_eq!(sink.flush_to_windows(&mut manager), 0);

        let win = manager.backend().windows.get(&handle).unwrap();
        assert!(win.presented_frames.is_empty());
        assert_eq!(win.cleared_count, 1);
        assert!(manager.descriptor(key).unwrap().frame_cleared);
    }
}
