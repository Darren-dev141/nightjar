#pragma once

#include <vulkan/vulkan.h>

#include <unistd.h>

#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <string>
#include <utility>

// The decisions behind the linear front buffer (vulkan_renderer_linear.cpp), without Android
// dependencies so tests/front_buffer_compression_test.cpp can run them on the host.
//
// An Adreno driver can ask gralloc for UBWC on a swapchain image although the app asked for none
// (nightjar#399). Qualcomm's gralloc ignores that for a buffer the CPU may read, which no swapchain
// usage can ask for, so the picture then goes into a buffer of our own on a layer above the
// window's.
namespace vkr {

// AHARDWAREBUFFER_FORMAT_* for a swapchain format, 0 for one the layer does not take
inline uint32_t linearBufferFormat(VkFormat format) {
    switch (format) {
        case VK_FORMAT_R8G8B8A8_UNORM: return 1;               // R8G8B8A8_UNORM
        case VK_FORMAT_A2B10G10R10_UNORM_PACK32: return 0x2b;  // R10G10B10A2_UNORM
        default: return 0;
    }
}

// The ANATIVEWINDOW_TRANSFORM_* that undoes a pre-rotation, as the Vulkan loader sets on a swapchain
inline int32_t linearBufferTransform(VkSurfaceTransformFlagBitsKHR preTransform) {
    switch (preTransform) {
        case VK_SURFACE_TRANSFORM_ROTATE_90_BIT_KHR: return 7;   // ROTATE_270
        case VK_SURFACE_TRANSFORM_ROTATE_180_BIT_KHR: return 3;  // ROTATE_180
        case VK_SURFACE_TRANSFORM_ROTATE_270_BIT_KHR: return 4;  // ROTATE_90
        default: return 0;
    }
}

// AHARDWAREBUFFER_USAGE_FRONT_BUFFER is Android 13's
inline constexpr int kLinearLayerApi = 33;

// Only debug.nightjar.linear_front_buffer 0 turns the layer off, for comparing both on one device
inline bool linearLayerSwitchedOff(const char* property) {
    return property[0] == '0' && property[1] == '\0';
}

struct LinearLayerCase {
    bool confirmedUncompressed = false;  // The driver says the swapchain's image is not compressed
    bool switchedOff = false;            // debug.nightjar.linear_front_buffer 0
    bool failedBefore = false;           // In this stream
    bool hdr = false;                    // HDR metadata travels with the swapchain
    bool functions = false;              // The NDK and Vulkan entry points, and sync fd export
    int api = 0;
    VkSurfaceFormatKHR format {VK_FORMAT_UNDEFINED, VK_COLOR_SPACE_SRGB_NONLINEAR_KHR};

    // Why the swapchain's own image stays the front buffer, or nullptr to try the layer
    const char* refusal() const {
        if (confirmedUncompressed) return "not needed";
        if (switchedOff) return "switched off";
        if (failedBefore) return "failed before";
        if (hdr) return "HDR";
        if (api < kLinearLayerApi) return "needs Android 13";
        if (!functions) return "missing functions";
        if (!linearBufferFormat(format.format) || format.colorSpace != VK_COLOR_SPACE_SRGB_NONLINEAR_KHR) {
            return "output format";
        }
        return nullptr;
    }
};

// A file that is there while the layer is being set up, with the number of starts in a row that never
// got to the end of it. One can be an app closed in just that moment, or a second stream in split
// screen; after two the driver crashes or hangs there, and the layer isn't tried again with the same
// app version and driver.
class LinearSetUpMark {
public:
    LinearSetUpMark() = default;
    LinearSetUpMark(std::string path, std::string attempt) : path_(std::move(path)), attempt_(std::move(attempt)) {}

    bool stands() const { return read() == attempt_ + " 2"; }

    bool set() const {
        const std::string text = attempt_ + (read() == attempt_ + " 1" ? " 2" : " 1");
        FILE* file = path_.empty() ? nullptr : fopen(path_.c_str(), "w");
        if (!file) return false;
        const bool written = fwrite(text.data(), 1, text.size(), file) == text.size() &&
                fflush(file) == 0 && fsync(fileno(file)) == 0;  // Also when the device goes down with the driver
        return fclose(file) == 0 && written;
    }

    void clear() const { remove(path_.c_str()); }

private:
    std::string read() const {
        FILE* file = path_.empty() ? nullptr : fopen(path_.c_str(), "r");
        if (!file) return {};
        char left[128] = {};
        const size_t length = fread(left, 1, sizeof(left) - 1, file);
        fclose(file);
        return std::string(left, length);
    }

    std::string path_;
    std::string attempt_;
};

// Sets the layer up, or says why the swapchain's own image stays the front buffer. The layer has
// create() (what failed, or nullptr), isLinear(), stuck() (the GPU was lost or never finished) and drop().
template <typename Layer>
const char* setUpLinearLayer(const LinearLayerCase& query, const LinearSetUpMark& mark, Layer&& layer) {
    if (const char* refusal = query.refusal()) return refusal;
    if (mark.stands()) return "crashed or hung in earlier starts";
    if (!mark.set()) return "no place to note its start";
    const char* failure = layer.create();
    if (!failure && !layer.isLinear()) failure = "the buffer is not linear";
    if (!layer.stuck()) mark.clear();
    if (failure) layer.drop();
    return failure;
}

// Proves that a buffer is linear: the GPU clears it to black with single lit pixels spread over
// it, and the CPU looks for each at row * stride + column, with black around it. Tiled or
// compressed memory has them elsewhere.
struct LinearProbe {
    static constexpr uint32_t kGrid = 8;
    static constexpr uint32_t kPoints = kGrid * kGrid;
    static constexpr uint32_t kMinSize = kGrid * 8;

    static VkOffset2D point(uint32_t index, VkExtent2D extent) {
        const uint32_t column = index % kGrid;
        const uint32_t row = index / kGrid;
        // Off the grid by a little that differs per point, so they don't all share a place in a tile
        return {static_cast<int32_t>((2 * column + 1) * extent.width / (2 * kGrid) + row % 3),
                static_cast<int32_t>((2 * row + 1) * extent.height / (2 * kGrid) + column % 3)};
    }

    // Channels fully on or off, which every format stores exactly
    static VkClearColorValue color(uint32_t index) {
        const uint32_t bits = channels(index);
        return {{bits & 1 ? 1.0f : 0.0f, bits & 2 ? 1.0f : 0.0f, bits & 4 ? 1.0f : 0.0f, 1.0f}};
    }

    // pixels has rows of stridePixels 32-bit pixels
    static bool matches(const void* pixels, uint32_t stridePixels, VkExtent2D extent, VkFormat format) {
        if (!pixels || stridePixels < extent.width || extent.width < kMinSize || extent.height < kMinSize) {
            return false;
        }
        const auto* rows = static_cast<const uint32_t*>(pixels);
        const auto at = [&](int32_t x, int32_t y) {
            return rows[static_cast<size_t>(y) * stridePixels + static_cast<size_t>(x)];
        };
        const uint32_t black = packed(0, format);
        for (uint32_t i = 0; i < kPoints; i++) {
            const VkOffset2D p = point(i, extent);
            if (at(p.x, p.y) != packed(channels(i), format) || at(p.x - 1, p.y) != black ||
                    at(p.x + 1, p.y) != black || at(p.x, p.y - 1) != black || at(p.x, p.y + 1) != black) {
                return false;
            }
        }
        return true;
    }

    static uint32_t packed(uint32_t bits, VkFormat format) {
        const bool tenBit = format == VK_FORMAT_A2B10G10R10_UNORM_PACK32;
        const uint32_t full = tenBit ? 0x3ff : 0xff;
        const uint32_t shift = tenBit ? 10 : 8;
        return (bits & 1 ? full : 0) | (bits & 2 ? full << shift : 0) | (bits & 4 ? full << (2 * shift) : 0) |
               (tenBit ? 3u << 30 : 0xffu << 24);
    }

private:
    static uint32_t channels(uint32_t index) { return (index + 3 * (index / kGrid)) % 7 + 1; }
};

}  // namespace vkr
