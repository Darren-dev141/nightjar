/* Nightjar calls the Rust fallback directly. Keep its C ABI private so that
   FFmpeg resolves its dav1d imports in the shared library it was built for. */
{
    local: dav1d_*;
};
