#include <cassert>
#include <cmath>
#include <limits>
#include "../../main/jni/lens_draw.h"

namespace {

void near(float actual, float expected) {
    assert(std::abs(actual - expected) < 0.01f);
}

constexpr float kNoLimit = 100000.0f;

// Where the pass shows the point (u, v) of the picture, 0 to 1, in the output as it is seen.
void shownAt(const LensPass &pass, float bufferW, float bufferH, int turns, float u, float v, float *x, float *y) {
    // The inverse of lensRotate()'s case for the viewport, whose shader turns the picture with it
    const LensRect &r = pass.viewport;
    switch (turns) {
        case 1:
            *x = r.y + u * r.height;
            *y = bufferW - r.x - r.width + v * r.width;
            break;
        case 2:
            *x = bufferW - r.x - r.width + u * r.width;
            *y = bufferH - r.y - r.height + v * r.height;
            break;
        case 3:
            *x = bufferH - r.y - r.height + u * r.height;
            *y = r.x + v * r.width;
            break;
        default:
            *x = r.x + u * r.width;
            *y = r.y + v * r.height;
            break;
    }
}

void theSpotStaysAndTheRestMovesAwayFromIt() {
    const LensDraw lens {0.7f, 0.1f, 0.2f, 0.4f, 0.85f, 0.2f, 3.0f};
    for (int turns = 0; turns < 4; ++turns) {
        const uint32_t w = turns % 2 ? 1080 : 2400, h = turns % 2 ? 2400 : 1080;
        LensPass pass {};
        assert(lensPass(lens, {0, 0, 2400, 1080}, w, h, turns, kNoLimit, &pass));
        float x, y;
        shownAt(pass, float(w), float(h), turns, 0.85f, 0.2f, &x, &y);
        near(x, 0.85f * 2400);
        near(y, 0.2f * 1080);
        // A tenth of the picture to the left is three tenths away
        shownAt(pass, float(w), float(h), turns, 0.75f, 0.2f, &x, &y);
        near(x, 0.55f * 2400);
        near(y, 0.2f * 1080);
    }
}

void theScissorIsTheLensInTheBuffersOrientation() {
    const LensDraw lens {0.75f, 0.1f, 0.25f, 0.5f, 0.9f, 0.2f, 2.0f};
    const LensRect picture {0, 0, 2400, 1080};
    LensPass pass {};
    assert(lensPass(lens, picture, 2400, 1080, 0, kNoLimit, &pass));
    assert(pass.scissorX == 1800 && pass.scissorY == 108 && pass.scissorWidth == 600 && pass.scissorHeight == 540);
    assert(lensPass(lens, picture, 1080, 2400, 1, kNoLimit, &pass));
    assert(pass.scissorX == 1080 - 540 - 108 && pass.scissorY == 1800);
    assert(pass.scissorWidth == 540 && pass.scissorHeight == 600);
    assert(lensPass(lens, picture, 2400, 1080, 2, kNoLimit, &pass));
    assert(pass.scissorX == 0 && pass.scissorY == 1080 - 540 - 108);
    assert(lensPass(lens, picture, 1080, 2400, 3, kNoLimit, &pass));
    assert(pass.scissorX == 108 && pass.scissorY == 0);
}

void aLetterboxedPictureIsEnlargedFromWhereItIs() {
    // PyroWave centres a 16:9 picture in a wider surface itself
    const LensRect picture {240, 0, 1920, 1080};
    const LensDraw lens {0.1f, 0.0f, 0.2f, 0.4f, 0.1f, 0.0f, 2.0f};
    LensPass pass {};
    assert(lensPass(lens, picture, 2400, 1080, 0, kNoLimit, &pass));
    near(pass.viewport.x, 240);
    near(pass.viewport.y, 0);
    near(pass.viewport.width, 3840);
}

void theViewportStaysWithinTheDevicesLimit() {
    const LensDraw lens {0.5f, 0.5f, 0.2f, 0.2f, 0.6f, 0.6f, 6.0f};
    LensPass pass {};
    assert(lensPass(lens, {0, 0, 2400, 1080}, 2400, 1080, 0, 8192, &pass));
    assert(pass.viewport.width <= 8192.01f && pass.viewport.height <= 8192.01f);
    near(pass.viewport.width / pass.viewport.height, 2400.0f / 1080.0f);
    float x, y;
    shownAt(pass, 2400, 1080, 0, 0.6f, 0.6f, &x, &y);
    near(x, 1440);
    near(y, 648);
    // A picture past the limit already is drawn as large as it is, never smaller
    assert(lensPass(lens, {0, 0, 9000, 1080}, 9000, 1080, 0, 8192, &pass));
    near(pass.viewport.width, 9000);
}

void nothingIsDrawnForAClosedOrBrokenLens() {
    const LensRect picture {0, 0, 2400, 1080};
    LensPass pass {};
    assert(!lensPass(LensDraw(), picture, 2400, 1080, 0, kNoLimit, &pass));
    assert(!lensPass({1.2f, 0.1f, 0.2f, 0.2f, 0.9f, 0.1f, 2.0f}, picture, 2400, 1080, 0, kNoLimit, &pass));
    assert(!lensPass({0.1f, 0.1f, 0.0f, 0.2f, 0.9f, 0.1f, 2.0f}, picture, 2400, 1080, 0, kNoLimit, &pass));
    const float nan = std::numeric_limits<float>::quiet_NaN();
    assert(!lensPass({nan, 0.1f, 0.2f, 0.2f, 0.9f, 0.1f, 2.0f}, picture, 2400, 1080, 0, kNoLimit, &pass));
    assert(!lensPass({0.1f, 0.1f, 0.2f, 0.2f, 0.9f, 0.1f, 2.0f}, {0, 0, 0, 0}, 2400, 1080, 0, kNoLimit, &pass));
    // Half off the output: the scissor ends at its edge
    assert(lensPass({0.9f, -0.1f, 0.2f, 0.2f, 0.9f, 0.1f, 2.0f}, picture, 2400, 1080, 0, kNoLimit, &pass));
    assert(pass.scissorX == 2160 && pass.scissorWidth == 240 && pass.scissorY == 0 && pass.scissorHeight == 108);
}

void aDrawKnowsWhetherTheLensChangedSince() {
    LensState state;
    LensDraw lens;
    uint32_t drawn = 0;
    assert(!state.changed(drawn));
    drawn = state.take(&lens);
    assert(lens.zoom == 0.0f);
    state.set({0.1f, 0.1f, 0.2f, 0.2f, 0.1f, 0.1f, 2.0f});
    assert(state.changed(drawn));
    drawn = state.take(&lens);
    assert(lens.zoom == 2.0f && !state.changed(drawn));
    state.set(LensDraw());
    assert(state.changed(drawn));
    drawn = state.take(&lens);
    assert(lens.zoom == 0.0f && !state.changed(drawn));
}

}  // namespace

int main() {
    theSpotStaysAndTheRestMovesAwayFromIt();
    theScissorIsTheLensInTheBuffersOrientation();
    aLetterboxedPictureIsEnlargedFromWhereItIs();
    theViewportStaysWithinTheDevicesLimit();
    nothingIsDrawnForAClosedOrBrokenLens();
    aDrawKnowsWhetherTheLensChangedSince();
}
