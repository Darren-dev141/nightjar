## desktop
- **Linux:** Before the first HEVC or AV1 stream, Nightjar now checks that the graphics driver decodes a picture with the right colors. If it doesn't, the next decoder takes over and Nightjar tells you, instead of showing you a black or garbled picture.
- **Linux:** With **Native decoders** on, a graphics driver that hangs no longer keeps a stream from starting, and a decoder that failed isn't tried again at every reconnect.
