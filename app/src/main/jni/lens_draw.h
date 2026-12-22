// The magnifier for the native renderers (docs/designs/38-magnifier.md): the picture drawn a second
// time through a viewport enlarged about one spot, cut to the lens. The Vulkan video renderer and
// the PyroWave renderer share it, and MagnifierLens.java does the same for OpenGL. Free of Vulkan types
// for the host tests (app/src/test/native/lens_draw_test.cpp).
#pragma once

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <mutex>

// What to draw, as nightjar_policy::magnifier::Draw has it: the lens and the spot as fractions of
// the renderer's output before any pre-rotation. A zoom of 0 is a closed lens.
struct LensDraw {
    float x = 0.0f;
    float y = 0.0f;
    float width = 0.0f;
    float height = 0.0f;
    float spotX = 0.0f;
    float spotY = 0.0f;
    float zoom = 0.0f;
};

struct LensRect {
    float x, y, width, height;
};

// The second draw's viewport and scissor, in the swapchain image's own orientation.
struct LensPass {
    LensRect viewport;
    int32_t scissorX, scissorY;
    uint32_t scissorWidth, scissorHeight;
};

// `rect` of an output as it is seen, in a buffer pre-rotated by clockwise quarter turns
// (pyroRotateViewport() is the same for PyroWave's own viewport).
inline LensRect lensRotate(const LensRect &rect, float bufferWidth, float bufferHeight, int quarterTurns) {
    switch (quarterTurns) {
        case 1: return {bufferWidth - rect.height - rect.y, rect.x, rect.height, rect.width};
        case 2: return {bufferWidth - rect.width - rect.x, bufferHeight - rect.height - rect.y,
                        rect.width, rect.height};
        case 3: return {rect.y, bufferHeight - rect.width - rect.x, rect.height, rect.width};
        default: return rect;
    }
}

// The pass for `lens`, of a renderer that draws the whole picture to `picture` in an output as it
// is seen, held in a bufferWidth x bufferHeight image pre-rotated by `quarterTurns`. The zoom is
// held to what a viewport of `maxViewport` pixels a side can show. False when nothing of the lens
// is on the output.
inline bool lensPass(const LensDraw &lens, const LensRect &picture, uint32_t bufferWidth, uint32_t bufferHeight,
                     int quarterTurns, float maxViewport, LensPass *pass) {
    const bool finite = std::isfinite(lens.x) && std::isfinite(lens.y) && std::isfinite(lens.width) &&
            std::isfinite(lens.height) && std::isfinite(lens.spotX) && std::isfinite(lens.spotY) &&
            std::isfinite(lens.zoom);
    if (!finite || lens.zoom < 1.0f || !(picture.width > 0.0f && picture.height > 0.0f)) return false;
    const float bufferW = static_cast<float>(bufferWidth);
    const float bufferH = static_cast<float>(bufferHeight);
    const bool turned = quarterTurns % 2 != 0;
    const float outputW = turned ? bufferH : bufferW;
    const float outputH = turned ? bufferW : bufferH;

    const float zoom = std::max(1.0f, std::min(lens.zoom, maxViewport / std::max(picture.width, picture.height)));
    const float spotX = lens.spotX * outputW;
    const float spotY = lens.spotY * outputH;
    const LensRect enlarged {spotX + (picture.x - spotX) * zoom, spotY + (picture.y - spotY) * zoom,
                             picture.width * zoom, picture.height * zoom};
    pass->viewport = lensRotate(enlarged, bufferW, bufferH, quarterTurns);

    const LensRect cut = lensRotate({lens.x * outputW, lens.y * outputH, lens.width * outputW, lens.height * outputH},
                                    bufferW, bufferH, quarterTurns);
    // Whole pixels, and never outside the image, which a scissor may not be
    const float left = std::clamp(std::round(cut.x), 0.0f, bufferW);
    const float top = std::clamp(std::round(cut.y), 0.0f, bufferH);
    const float right = std::clamp(std::round(cut.x + cut.width), 0.0f, bufferW);
    const float bottom = std::clamp(std::round(cut.y + cut.height), 0.0f, bufferH);
    if (right <= left || bottom <= top) return false;
    pass->scissorX = static_cast<int32_t>(left);
    pass->scissorY = static_cast<int32_t>(top);
    pass->scissorWidth = static_cast<uint32_t>(right - left);
    pass->scissorHeight = static_cast<uint32_t>(bottom - top);
    return true;
}

// The lens as the app last set it, read by the thread that draws. Closed, a draw reads two atomics.
class LensState {
public:
    void set(const LensDraw &lens) {
        std::lock_guard<std::mutex> lock(mutex_);
        lens_ = lens;
        open_.store(lens.zoom > 0.0f, std::memory_order_release);
        version_.fetch_add(1, std::memory_order_release);
    }

    // The lens to draw now, and the version to remember once the draw is submitted (changed()).
    // Read first, so a lens set meanwhile shows as changed.
    uint32_t take(LensDraw *lens) const {
        const uint32_t version = version_.load(std::memory_order_acquire);
        if (open_.load(std::memory_order_acquire)) {
            std::lock_guard<std::mutex> lock(mutex_);
            *lens = lens_;
        } else {
            *lens = LensDraw();
        }
        return version;
    }

    // Whether the lens changed since the draw that took version `drawn`.
    bool changed(uint32_t drawn) const { return version_.load(std::memory_order_acquire) != drawn; }

private:
    mutable std::mutex mutex_;
    LensDraw lens_;
    std::atomic<bool> open_ {false};
    std::atomic<uint32_t> version_ {0};
};

// Only a picture that stands still is drawn again for a lens that moved: one this young is
// followed by another, which carries the change.
constexpr int64_t kLensStillNs = 50'000'000;
