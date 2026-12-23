// Host test with Vulkan headers only, part of client/scripts/test-native.sh. Alone, from vulkan/:
// c++ -std=c++17 tests/front_buffer_compression_test.cpp -o /tmp/front-buffer && /tmp/front-buffer
#include "../front_buffer_compression.h"
#include "../linear_front_buffer.h"

#include <cassert>
#include <cstring>
#include <initializer_list>
#include <string>
#include <vector>

using vkr::FrontBufferCompression;
using vkr::LinearLayerCase;
using vkr::LinearProbe;
using vkr::LinearSetUpMark;

static void bothFeaturesAreRequired() {
    static VkBool32 image, swapchain;
    for (image = 0; image <= 1; ++image) {
        for (swapchain = 0; swapchain <= 1; ++swapchain) {
            FrontBufferCompression control;
            control.query([](VkPhysicalDevice, VkPhysicalDeviceFeatures2* features) {
                assert(features->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2);
                auto* images = static_cast<VkPhysicalDeviceImageCompressionControlFeaturesEXT*>(features->pNext);
                assert(images->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_COMPRESSION_CONTROL_FEATURES_EXT);
                auto* chains = static_cast<VkPhysicalDeviceImageCompressionControlSwapchainFeaturesEXT*>(images->pNext);
                assert(chains->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_COMPRESSION_CONTROL_SWAPCHAIN_FEATURES_EXT);
                images->imageCompressionControl = image;
                chains->imageCompressionControlSwapchain = swapchain;
            }, VK_NULL_HANDLE);
            assert(control.enabled == (image && swapchain));
        }
    }
}

static void createSwapchain(bool enabled, VkPresentModeKHR mode, VkResult first, VkResult retry = VK_SUCCESS) {
    FrontBufferCompression compression;
    compression.enabled = enabled;
    VkImageFormatListCreateInfo formats {VK_STRUCTURE_TYPE_IMAGE_FORMAT_LIST_CREATE_INFO};
    VkSwapchainCreateInfoKHR info {VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR};
    info.pNext = &formats;
    info.oldSwapchain = reinterpret_cast<VkSwapchainKHR>(1);
    info.imageFormat = VK_FORMAT_A2B10G10R10_UNORM_PACK32;
    info.presentMode = mode;
    info.minImageCount = mode == VK_PRESENT_MODE_SHARED_CONTINUOUS_REFRESH_KHR ? 1 : 5;
    const bool request = enabled && mode == VK_PRESENT_MODE_SHARED_CONTINUOUS_REFRESH_KHR;
    int calls = 0, refusals = 0;
    const auto create = [&](const VkSwapchainCreateInfoKHR& attempt) {
        assert(attempt.presentMode == mode && attempt.minImageCount == info.minImageCount);
        assert(attempt.imageFormat == info.imageFormat);
        assert(attempt.oldSwapchain == (calls ? VK_NULL_HANDLE : info.oldSwapchain));
        if (request && calls == 0) {
            const auto* control = static_cast<const VkImageCompressionControlEXT*>(attempt.pNext);
            assert(control->sType == VK_STRUCTURE_TYPE_IMAGE_COMPRESSION_CONTROL_EXT);
            assert(control->flags == VK_IMAGE_COMPRESSION_DISABLED_EXT && control->pNext == &formats);
            assert(!control->pFixedRateFlags && !control->compressionControlPlaneCount);
        } else {
            assert(attempt.pNext == &formats);
        }
        return ++calls == 1 ? first : retry;
    };
    const VkResult result = compression.create(info, create, [&](VkResult error) {
        assert(error == first && calls == 1);
        ++refusals;
    });
    const bool fallback = request && first != VK_SUCCESS && first != VK_ERROR_DEVICE_LOST;
    assert(calls == (fallback ? 2 : 1) && refusals == (fallback ? 1 : 0));
    assert(result == (fallback ? retry : first));
}

static void chainLinksBothFeatureStructs() {
    FrontBufferCompression control;
    control.images.pNext = nullptr;
    int sentinel = 0;
    control.swapchains.pNext = &sentinel;
    void* head = control.chain(nullptr);
    assert(head == &control.images);
    assert(control.images.pNext == &control.swapchains);
    assert(control.swapchains.pNext == nullptr);
    head = control.chain(&sentinel);
    assert(head == &control.images);
    assert(control.images.pNext == &control.swapchains);
    assert(control.swapchains.pNext == &sentinel);
}

static void onlyReportDisabledWhenConfirmed() {
    static VkImageCompressionFlagsEXT flags;
    static bool writeFlags = true;
    const auto query = [](VkDevice, VkImage, const VkImageSubresource2EXT* subresource, VkSubresourceLayout2EXT* layout) {
        assert(subresource->imageSubresource.aspectMask == VK_IMAGE_ASPECT_COLOR_BIT);
        auto* properties = static_cast<VkImageCompressionPropertiesEXT*>(layout->pNext);
        assert(properties->sType == VK_STRUCTURE_TYPE_IMAGE_COMPRESSION_PROPERTIES_EXT);
        assert(properties->imageCompressionFlags == VK_IMAGE_COMPRESSION_FLAG_BITS_MAX_ENUM_EXT);
        if (writeFlags) properties->imageCompressionFlags = flags;
    };
    FrontBufferCompression compression;
    auto state = [&] { return compression.reported(query, VK_NULL_HANDLE, VK_NULL_HANDLE); };
    auto detail = [&] { return compression.report(query, VK_NULL_HANDLE, VK_NULL_HANDLE); };
    flags = VK_IMAGE_COMPRESSION_DISABLED_EXT;
    assert(!strcmp(state(), "unknown"));
    compression.enabled = true;
    assert(!strcmp(compression.reported(nullptr, VK_NULL_HANDLE, VK_NULL_HANDLE), "unknown"));

    // Untouched pNext must report unknown / DefaultOrUnknown rather than aliasing VK_IMAGE_COMPRESSION_DEFAULT_EXT (0).
    writeFlags = false;
    auto untouched = detail();
    assert(!strcmp(untouched.label, "unknown")
           && untouched.state == FrontBufferCompression::State::DefaultOrUnknown
           && !untouched.disabledConfirmed
           && !untouched.compressionConfirmedActive
           && untouched.compressionMayBeActive());

    writeFlags = true;
    flags = VK_IMAGE_COMPRESSION_DISABLED_EXT;
    auto disabled = detail();
    assert(!strcmp(disabled.label, "disabled")
           && disabled.state == FrontBufferCompression::State::ConfirmedDisabled
           && disabled.disabledConfirmed
           && !disabled.compressionConfirmedActive
           && !disabled.compressionMayBeActive());

    // Default behavior must be classified as DefaultOrUnknown (may be active), NOT ConfirmedActive.
    flags = VK_IMAGE_COMPRESSION_DEFAULT_EXT;
    auto def = detail();
    assert(strstr(def.label, "default")
           && def.state == FrontBufferCompression::State::DefaultOrUnknown
           && !def.disabledConfirmed
           && !def.compressionConfirmedActive
           && def.compressionMayBeActive());

    flags = VK_IMAGE_COMPRESSION_FIXED_RATE_DEFAULT_EXT;
    auto fixedDef = detail();
    assert(strstr(fixedDef.label, "fixed rate")
           && fixedDef.state == FrontBufferCompression::State::ConfirmedActive
           && !fixedDef.disabledConfirmed
           && fixedDef.compressionConfirmedActive
           && fixedDef.compressionMayBeActive());

    flags = VK_IMAGE_COMPRESSION_FIXED_RATE_EXPLICIT_EXT;
    auto fixed = detail();
    assert(!strcmp(fixed.label, "fixed rate")
           && fixed.state == FrontBufferCompression::State::ConfirmedActive
           && !fixed.disabledConfirmed
           && fixed.compressionConfirmedActive
           && fixed.compressionMayBeActive());

    // compressionUnconfirmed is true only when shared front-buffer mode is active,
    // compression disable was requested (enabled), and the driver did not confirm disabled.
    assert(!compression.compressionUnconfirmed(false, fixed));
    assert(!compression.compressionUnconfirmed(false, def));
    assert(!compression.compressionUnconfirmed(true, disabled));
    assert(compression.compressionUnconfirmed(true, untouched));
    assert(compression.compressionUnconfirmed(true, def));
    assert(compression.compressionUnconfirmed(true, fixedDef));
    assert(compression.compressionUnconfirmed(true, fixed));

    FrontBufferCompression unavailable;
    assert(!unavailable.compressionUnconfirmed(true, fixed));
    assert(!unavailable.compressionUnconfirmed(true, def));
    assert(!unavailable.compressionUnconfirmed(true, untouched));
}

static LinearLayerCase linearCase() {
    LinearLayerCase query;
    query.functions = true;
    query.api = vkr::kLinearLayerApi;
    query.format = {VK_FORMAT_A2B10G10R10_UNORM_PACK32, VK_COLOR_SPACE_SRGB_NONLINEAR_KHR};
    return query;
}

static void linearLayerOnlyWhereTheDriverConfirmsNothing() {
    assert(linearCase().refusal() == nullptr);
    LinearLayerCase query = linearCase();
    query.format.format = VK_FORMAT_R8G8B8A8_UNORM;
    assert(query.refusal() == nullptr);

    const auto refused = [](void (*change)(LinearLayerCase&), const char* why) {
        LinearLayerCase query = linearCase();
        change(query);
        assert(query.refusal() && !strcmp(query.refusal(), why));
    };
    // A confirmed image never changes, whatever else holds and whatever the switch says
    refused([](LinearLayerCase& q) { q.confirmedUncompressed = true; }, "not needed");
    for (const char* property : {"", "1", "0"}) {
        LinearLayerCase confirmed = linearCase();
        confirmed.confirmedUncompressed = true;
        confirmed.switchedOff = vkr::linearLayerSwitchedOff(property);
        assert(confirmed.refusal() && !strcmp(confirmed.refusal(), "not needed"));
        LinearLayerCase unconfirmed = linearCase();
        unconfirmed.switchedOff = vkr::linearLayerSwitchedOff(property);
        const char* refusal = unconfirmed.refusal();
        assert(!strcmp(property, "0") ? refusal && !strcmp(refusal, "switched off") : !refusal);
    }
    refused([](LinearLayerCase& q) { q.switchedOff = true; }, "switched off");
    refused([](LinearLayerCase& q) { q.failedBefore = true; }, "failed before");
    refused([](LinearLayerCase& q) { q.hdr = true; }, "HDR");
    refused([](LinearLayerCase& q) { q.api = 32; }, "needs Android 13");
    refused([](LinearLayerCase& q) { q.functions = false; }, "missing functions");
    refused([](LinearLayerCase& q) { q.format.format = VK_FORMAT_R16G16B16A16_SFLOAT; }, "output format");
    refused([](LinearLayerCase& q) { q.format.colorSpace = VK_COLOR_SPACE_HDR10_ST2084_EXT; }, "output format");
}

// Stands in for the renderer: what it is asked, in order, and what goes wrong
struct FakeLayer {
    const char* refused = nullptr;
    bool linear = true;
    bool gpuStuck = false;
    std::string path;
    std::string calls;

    bool isMarked() const { return access(path.c_str(), F_OK) == 0; }

    const char* create() {
        assert(isMarked());  // A crash from here on is remembered
        calls += "create ";
        return refused;
    }
    bool isLinear() {
        assert(isMarked());
        calls += "check ";
        return linear && !gpuStuck;
    }
    bool stuck() { return gpuStuck; }
    void drop() { calls += "drop "; }
};

static void setUpGoesBackToTheSharedImageAndRemembersAStuckDriver() {
    const std::string path = "linear-mark-" + std::to_string(getpid());
    const LinearSetUpMark mark(path, "459 driver 1");
    const auto setUp = [&](FakeLayer& layer, const LinearSetUpMark& with, const char* expected, const char* calls,
                           const LinearLayerCase& query = linearCase()) {
        layer.path = path;
        const char* refusal = vkr::setUpLinearLayer(query, with, layer);
        assert(expected ? refusal && !strcmp(refusal, expected) : !refusal);
        assert(layer.calls == calls);
    };
    LinearLayerCase confirmed = linearCase();
    confirmed.confirmedUncompressed = true;
    FakeLayer untouched, good, refused, tiled;
    setUp(untouched, mark, "not needed", "", confirmed);
    setUp(good, mark, nullptr, "create check ");
    refused.refused = "the buffer was refused";
    setUp(refused, mark, "the buffer was refused", "create drop ");
    tiled.linear = false;
    setUp(tiled, mark, "the buffer is not linear", "create check drop ");
    assert(access(path.c_str(), F_OK) != 0);  // None of these is a reason not to try again

    // One start that never got to the end may have been closed in that moment; only a second one counts
    const auto getStuck = [&](const LinearSetUpMark& with) {
        FakeLayer stuck;
        stuck.gpuStuck = true;
        setUp(stuck, with, "the buffer is not linear", "create check drop ");
    };
    FakeLayer afterOne, refusedNow, stillRefused, updated, otherDriver, nowhere;
    getStuck(mark);
    assert(!mark.stands());
    setUp(afterOne, mark, nullptr, "create check ");
    getStuck(mark);
    getStuck(mark);
    assert(mark.stands());
    setUp(refusedNow, mark, "crashed or hung in earlier starts", "");
    setUp(stillRefused, mark, "crashed or hung in earlier starts", "");
    const LinearSetUpMark newApp(path, "460 driver 1"), newDriver(path, "459 driver 2");
    setUp(updated, newApp, nullptr, "create check ");
    getStuck(mark);
    getStuck(newDriver);  // The first for this driver
    setUp(otherDriver, newDriver, nullptr, "create check ");
    assert(!mark.stands() && !newDriver.stands());
    const LinearSetUpMark noPlace(path + "/none", "459 driver 1");
    setUp(nowhere, noPlace, "no place to note its start", "");
}

static void layerTurnsPreRotationBack() {
    assert(vkr::linearBufferTransform(VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR) == 0);
    assert(vkr::linearBufferTransform(VK_SURFACE_TRANSFORM_ROTATE_90_BIT_KHR) == 7);
    assert(vkr::linearBufferTransform(VK_SURFACE_TRANSFORM_ROTATE_180_BIT_KHR) == 3);
    assert(vkr::linearBufferTransform(VK_SURFACE_TRANSFORM_ROTATE_270_BIT_KHR) == 4);
}

static void probeTellsLinearFromTiledMemory() {
    for (const VkExtent2D extent : {VkExtent2D {130, 64}, {1440, 2560}, {1904, 3040}, {1201, 1919}}) {
        for (const VkFormat format : {VK_FORMAT_R8G8B8A8_UNORM, VK_FORMAT_A2B10G10R10_UNORM_PACK32}) {
            const uint32_t stride = (extent.width + 63) / 64 * 64;
            const uint32_t rows = (extent.height + 63) / 64 * 64;
            const auto stored = [&](auto&& place) {
                std::vector<uint32_t> memory(static_cast<size_t>(stride) * rows, LinearProbe::packed(0, format));
                for (uint32_t i = 0; i < LinearProbe::kPoints; i++) {
                    const VkOffset2D p = LinearProbe::point(i, extent);
                    assert(p.x > 0 && p.y > 0 && p.x + 1 < static_cast<int32_t>(extent.width) &&
                           p.y + 1 < static_cast<int32_t>(extent.height));
                    const VkClearColorValue color = LinearProbe::color(i);
                    const uint32_t bits = (color.float32[0] > 0 ? 1 : 0) | (color.float32[1] > 0 ? 2 : 0) |
                                          (color.float32[2] > 0 ? 4 : 0);
                    assert(bits != 0 && color.float32[3] == 1.0f);
                    memory[place(static_cast<size_t>(p.x), static_cast<size_t>(p.y))] = LinearProbe::packed(bits, format);
                }
                return memory;
            };
            const auto linear = stored([&](size_t x, size_t y) { return y * stride + x; });
            assert(LinearProbe::matches(linear.data(), stride, extent, format));
            assert(!LinearProbe::matches(nullptr, stride, extent, format));
            assert(!LinearProbe::matches(linear.data(), extent.width - 1, extent, format));

            // The same pixels in tiles of common sizes, and linear behind a compression header
            for (const VkExtent2D tileSize : {VkExtent2D {4, 4}, {16, 4}, {64, 16}}) {
                const size_t tileWidth = tileSize.width, tileHeight = tileSize.height;
                const auto tiled = stored([&](size_t x, size_t y) {
                    const size_t tile = y / tileHeight * (stride / tileWidth) + x / tileWidth;
                    return tile * tileWidth * tileHeight + y % tileHeight * tileWidth + x % tileWidth;
                });
                assert(!LinearProbe::matches(tiled.data(), stride, extent, format));
            }
            const auto shifted = stored([&](size_t x, size_t y) { return (y * stride + x + 1024) % (stride * rows); });
            assert(!LinearProbe::matches(shifted.data(), stride, extent, format));

            // Memory the GPU never wrote through, as after a fast clear
            const std::vector<uint32_t> untouched(static_cast<size_t>(stride) * rows, 0);
            assert(!LinearProbe::matches(untouched.data(), stride, extent, format));
        }
    }
    assert(LinearProbe::packed(1, VK_FORMAT_R8G8B8A8_UNORM) == 0xff0000ffu);
    assert(LinearProbe::packed(4, VK_FORMAT_R8G8B8A8_UNORM) == 0xffff0000u);
    assert(LinearProbe::packed(1, VK_FORMAT_A2B10G10R10_UNORM_PACK32) == 0xc00003ffu);
    assert(LinearProbe::packed(4, VK_FORMAT_A2B10G10R10_UNORM_PACK32) == 0xfff00000u);
}

int main() {
    bothFeaturesAreRequired();
    chainLinksBothFeatureStructs();
    for (auto mode : {VK_PRESENT_MODE_FIFO_KHR, VK_PRESENT_MODE_MAILBOX_KHR}) {
        createSwapchain(true, mode, VK_ERROR_INITIALIZATION_FAILED);
    }
    constexpr auto shared = VK_PRESENT_MODE_SHARED_CONTINUOUS_REFRESH_KHR;
    createSwapchain(false, shared, VK_ERROR_INITIALIZATION_FAILED);
    createSwapchain(true, shared, VK_SUCCESS);
    createSwapchain(true, shared, VK_ERROR_DEVICE_LOST);
    createSwapchain(true, shared, VK_ERROR_FORMAT_NOT_SUPPORTED);
    createSwapchain(true, shared, VK_ERROR_INITIALIZATION_FAILED, VK_ERROR_OUT_OF_DATE_KHR);
    onlyReportDisabledWhenConfirmed();
    linearLayerOnlyWhereTheDriverConfirmsNothing();
    setUpGoesBackToTheSharedImageAndRemembersAStuckDriver();
    layerTurnsPreRotationBack();
    probeTellsLinearFromTiledMemory();
}
