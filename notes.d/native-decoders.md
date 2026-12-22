## desktop

- On Linux, **Native decoders** now decodes AV1 with VA-API too, on the graphics card that shows the picture. Each codec is checked once on your graphics card before it is used.
- With **Native decoders** on, a single lost frame no longer sends the stream back to FFmpeg.
- Fixed wrong blocks and colors with **Native decoders** on Linux in some H.264, HEVC and AV1 streams.
