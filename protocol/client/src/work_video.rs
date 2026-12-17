//! Private Work video for authenticated application windows. Receiving a
//! complete frame never grants input. Only the renderer can confirm that a
//! frame for this exact subscription and window reached the display.

use crate::video::{Frame, FrameType, VideoConfig, VideoEvent, VideoReceiver, VideoSignal};
use nightjar_policy::workstation::{
    FrameStamp, Role, catalog,
    panel::Scene,
    windows::{
        Incarnation, Rect, ReleaseReport, Surface, SurfaceFrame, SurfaceKey, SurfaceKind,
        SurfaceSnapshot, VideoBinding, VideoReservation, WindowController, WindowId,
    },
};
use rand_core::{OsRng, RngCore};
use rubylight_native_api::workspace::{Application, Topology};
pub use rubylight_wire::work_video::{Error, Invitation, Request, Track};
use rubylight_wire::work_video::{PACKET_SIZE, Stream};
use std::collections::BTreeMap;
use std::sync::{Mutex, Weak};

pub struct Pending {
    request: Request,
    reservation: VideoReservation,
}

impl Pending {
    pub fn new(
        controller: &mut WindowController,
        stamp: FrameStamp,
        revision: u64,
    ) -> Result<Self, Error> {
        let mut challenge = [0; 16];
        OsRng
            .try_fill_bytes(&mut challenge)
            .map_err(|_| Error::Unavailable)?;
        let request = Request {
            challenge,
            selection: stamp.selection_revision,
            presentation: stamp.presentation.raw(),
            revision,
            viewer: controller.session().scope().ok_or(Error::Stale)?.role == Role::Viewer,
        };
        request.validate()?;
        let reservation = controller
            .reserve_video(stamp, revision)
            .map_err(|_| Error::Stale)?;
        Ok(Self {
            request,
            reservation,
        })
    }

    pub fn request(&self) -> Request {
        self.request
    }

    fn check_tls(
        &self,
        controller: &WindowController,
        tls: &rubylight_wire::work_bind::Client,
        workspace: bool,
    ) -> Result<(), Error> {
        let stamp = self.reservation.stamp();
        if stamp.generation != tls.generation() {
            return Err(Error::Stale);
        }
        if workspace {
            if self.request.viewer
                || !controller
                    .session()
                    .scope()
                    .is_some_and(|scope| scope.owns_input())
            {
                return Err(Error::Denied);
            }
            controller
                .session()
                .check_workspace_attachment(stamp, tls.attachment())
                .map_err(|_| Error::Denied)?;
        }
        self.reservation
            .check(controller)
            .map_err(|_| Error::Stale)?;
        controller
            .session()
            .pin_video_transport(stamp, tls.connection_id(), |owner| {
                tls.pin_owner(owner).is_ok()
            })
            .map_err(|_| Error::Stale)?;
        Ok(())
    }

    /// Bind a pending local video reservation to the exact authenticated Work
    /// generation and produce the request bytes for the caller to send over
    /// TLS. Workspace requests are controller-only and require the current
    /// catalog attachment.
    pub fn negotiate(
        self,
        controller: &WindowController,
        tls: &mut rubylight_wire::work_bind::Client,
        workspace: bool,
    ) -> Result<(Negotiation, [u8; rubylight_wire::work_bind::REQUEST_LEN]), Error> {
        self.check_tls(controller, tls, workspace)?;
        let (wire, bytes) = tls.begin(rubylight_wire::work_bind::Request::Video {
            request: self.request,
            workspace,
        })?;
        Ok((
            Negotiation {
                pending: self,
                wire,
                workspace,
            },
            bytes,
        ))
    }

    pub fn accept(
        self,
        controller: &mut WindowController,
        attachment: &str,
        invite: Invitation,
    ) -> Result<(Video, ReleaseReport), Error> {
        let stamp = self.reservation.stamp();
        let streams = invite.accept(attachment, stamp.generation, self.request)?;
        self.install(
            controller,
            None,
            streams.into_iter().map(|stream| (stream, None)),
        )
    }

    /// Only the current paired workspace controller can accept saved
    /// application identities. Never infer them from window IDs or order.
    pub fn accept_workspace(
        self,
        controller: &mut WindowController,
        attachment: &str,
        invite: Invitation,
    ) -> Result<(Video, ReleaseReport), Error> {
        let stamp = self.reservation.stamp();
        controller
            .session()
            .check_workspace_attachment(stamp, attachment)
            .map_err(|_| Error::Denied)?;
        let (streams, topology) =
            invite.accept_with_topology(attachment, stamp.generation, self.request)?;
        self.install(
            controller,
            Some(topology),
            streams.into_iter().map(|(stream, app)| {
                (
                    stream,
                    Some(Application {
                        id: app.id,
                        reopen: app.reopen,
                    }),
                )
            }),
        )
    }

    fn install(
        self,
        controller: &mut WindowController,
        topology: Option<Topology>,
        streams: impl ExactSizeIterator<Item = (Stream, Option<Application>)>,
    ) -> Result<(Video, ReleaseReport), Error> {
        let stamp = self.reservation.stamp();
        let mut slots = BTreeMap::new();
        let mut surfaces = Vec::with_capacity(streams.len());
        for (Stream { track, key }, application) in streams {
            if let Some(displays) = &topology {
                displays
                    .placement_display(track.x, track.y, track.width, track.height, track.scale_pct)
                    .ok_or(Error::Invalid)?;
            }
            let surface = SurfaceKey::new(
                WindowId::new(track.window),
                Incarnation::new(track.incarnation),
            );
            let mut receiver = VideoReceiver::new(VideoConfig {
                format: track.format,
                packet_size: PACKET_SIZE,
                app_version: [7, 1, 431, -1],
                rfi: false,
                pyrowave_records: false,
                colorspace: track.colorspace,
                encryption_key: Some(*key),
                early_chunks: false,
                capture_timing: false,
            });
            receiver.set_hdr_active(track.hdr);
            slots.insert(
                surface,
                Slot {
                    track,
                    application,
                    receiver,
                    pending: None,
                    last: None,
                },
            );
            surfaces.push(Surface {
                key: surface,
                kind: SurfaceKind::Application,
                parent: None,
                modal: false,
                bounds: Rect {
                    x: track.x,
                    y: track.y,
                    width: track.width,
                    height: track.height,
                },
                scale_pct: track.scale_pct,
            });
        }
        let snapshot = SurfaceSnapshot {
            stamp,
            revision: self.request.revision,
            focused: surfaces.first().map(|s| s.key),
            surfaces,
        };
        let (binding, slots, release) = self
            .reservation
            .install(
                controller,
                snapshot,
                Slots {
                    data: Mutex::new(slots),
                    topology,
                },
            )
            .map_err(|_| Error::Stale)?;
        Ok((Video { binding, slots }, release))
    }
}

/// One outstanding TLS video negotiation retaining the local reservation and
/// the authenticated wire request until the matching reply is consumed.
pub struct Negotiation {
    pending: Pending,
    wire: rubylight_wire::work_bind::Pending,
    workspace: bool,
}

impl Negotiation {
    /// Recheck generation, workspace authorization, the exact current
    /// reservation, and transport ownership before consuming the matching TLS
    /// reply and installing the authenticated video subscription.
    pub fn accept(
        self,
        controller: &mut WindowController,
        tls: &mut rubylight_wire::work_bind::Client,
        response: &[u8],
    ) -> Result<(Video, ReleaseReport), Error> {
        self.pending.check_tls(controller, tls, self.workspace)?;
        let Self {
            pending,
            wire,
            workspace,
        } = self;
        let invitation = tls.finish(wire, response)?;
        let rubylight_wire::work_bind::Invitation::Video(invite) = invitation else {
            return Err(Error::Invalid);
        };
        if workspace {
            pending.accept_workspace(controller, tls.attachment(), invite)
        } else {
            pending.accept(controller, tls.attachment(), invite)
        }
    }
}

struct Slot {
    track: Track,
    application: Option<Application>,
    receiver: VideoReceiver,
    // At most one decode submission per surface. Tickets held by an old
    // renderer never keep the payload or the decryptor alive.
    pending: Option<Frame>,
    last: Option<u32>,
}
// Topology and application identities expire with their decryptors.
struct Slots {
    data: Mutex<BTreeMap<SurfaceKey, Slot>>,
    topology: Option<Topology>,
}

pub struct Video {
    binding: VideoBinding,
    slots: Weak<Slots>,
}

pub struct Picture {
    slots: Weak<Slots>,
    frame: SurfaceFrame,
}

impl Picture {
    pub fn surface(&self) -> SurfaceKey {
        self.frame.surface
    }
    pub fn revision(&self) -> u64 {
        self.frame.revision
    }
}

#[derive(Default)]
pub struct Received {
    pub picture: Option<Picture>,
    pub request_keyframe: bool,
}

impl Video {
    /// Build a placement snapshot only after every approved application
    /// reached the renderer. The slot table is retired with the video lease.
    pub fn workspace_scene(
        &self,
        controller: &WindowController,
    ) -> Result<(u64, Scene), catalog::Error> {
        let stamp = self
            .binding
            .check(controller)
            .map_err(|_| catalog::Error::Stale)?;
        controller.session().check_workspace_scope(stamp)?;
        let revision = self.binding.revision();
        let resources = self.slots.upgrade().ok_or(catalog::Error::Stale)?;
        let displays = resources
            .topology
            .as_ref()
            .ok_or(catalog::Error::Unavailable)?
            .displays();
        let slots = resources
            .data
            .lock()
            .map_err(|_| catalog::Error::Unavailable)?;
        let mut applications = Vec::with_capacity(slots.len());
        for (&key, slot) in slots.iter() {
            let app = slot.application.ok_or(catalog::Error::Unavailable)?;
            slot.last.ok_or(catalog::Error::Stale)?;
            applications.push((key, app));
        }
        let scene = controller.workspace_scene(stamp, revision, displays, &applications)?;
        Ok((revision, scene))
    }

    /// A routing hint selects exactly one decryptor. Never try another key
    /// after a failure or deliver data based on the clear video header.
    pub fn receive(
        &mut self,
        controller: &WindowController,
        key: SurfaceKey,
        packet: &[u8],
        now_us: u64,
    ) -> Result<Received, Error> {
        let stamp = self.binding.check(controller).map_err(|_| Error::Stale)?;
        let resources = self.slots.upgrade().ok_or(Error::Stale)?;
        let mut slots = resources.data.lock().map_err(|_| Error::Unavailable)?;
        let slot = slots.get_mut(&key).ok_or(Error::Stale)?;
        if packet.len() < 64 || packet.len() > slot.receiver.max_datagram_size() {
            return Err(Error::Invalid);
        }
        let before = slot.receiver.stats().decrypt_failures;
        let mut events = Vec::new();
        slot.receiver
            .receive_in_batch(packet, now_us, false, &mut events);
        if slot.receiver.stats().decrypt_failures != before {
            return Err(Error::Invalid);
        }
        let mut received = Received::default();
        for event in events {
            match event {
                VideoEvent::Frame(frame) => {
                    if !(1..=0x7fff_ffff).contains(&frame.number) {
                        return Err(Error::Invalid);
                    }
                    let tag = SurfaceFrame {
                        stamp,
                        snapshot_revision: self.binding.revision(),
                        surface: key,
                        revision: slot.track.base + u64::from(frame.number),
                    };
                    self.binding
                        .check_frame(controller, tag)
                        .map_err(|_| Error::Stale)?;
                    if frame.frame_type != FrameType::Idr
                        && slot.last.and_then(|n| n.checked_add(1)) != Some(frame.number)
                    {
                        // This also covers a renderer which skipped an outstanding
                        // submission. Never hand a decoder an orphaned delta.
                        slot.last = None;
                        slot.pending = None;
                        received.picture = None;
                        received.request_keyframe = true;
                        continue;
                    }
                    slot.pending = Some(frame);
                    received.picture = Some(Picture {
                        slots: self.slots.clone(),
                        frame: tag,
                    });
                }
                VideoEvent::Signal(
                    VideoSignal::RequestIdr | VideoSignal::InvalidateFrames { .. },
                ) => {
                    received.request_keyframe = true;
                }
                _ => {}
            }
        }
        Ok(received)
    }

    /// The callback decodes and displays this frame on its specified surface.
    /// On failure the caller should request an independent picture. No earlier
    /// ticket can be substituted and no receiver lock is held during rendering.
    pub fn present(
        &mut self,
        controller: &mut WindowController,
        picture: Picture,
        render: impl FnOnce(Track, &Frame) -> bool,
    ) -> Result<(), Error> {
        if !self.slots.ptr_eq(&picture.slots) {
            return Err(Error::Stale);
        }
        let tag = picture.frame;
        self.binding
            .check_frame(controller, tag)
            .map_err(|_| Error::Stale)?;
        let resources = self.slots.upgrade().ok_or(Error::Stale)?;
        let (track, frame) = {
            let mut slots = resources.data.lock().map_err(|_| Error::Unavailable)?;
            let slot = slots.get_mut(&tag.surface).ok_or(Error::Stale)?;
            if !slot
                .pending
                .as_ref()
                .is_some_and(|frame| slot.track.base + u64::from(frame.number) == tag.revision)
            {
                return Err(Error::Stale);
            }
            slot.last = None;
            (slot.track, slot.pending.take().ok_or(Error::Stale)?)
        };
        if !render(track, &frame) {
            return Err(Error::Unavailable);
        }
        self.binding
            .present(controller, tag)
            .map_err(|_| Error::Stale)?;
        let mut slots = resources.data.lock().map_err(|_| Error::Unavailable)?;
        let slot = slots.get_mut(&tag.surface).ok_or(Error::Stale)?;
        slot.last = Some(frame.number);
        slot.receiver.frame_decoded(frame.frame_type);
        Ok(())
    }
}
