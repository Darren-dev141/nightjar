// PackedHdr10Plus.java's native side: HDR10+ metadata on the window that the GL thread draws
// unpacked 4:4:4 pictures into, through the same call as the Vulkan renderer's window
// (../vulkan/hdr10plus_window.h). Called on that GL thread only, between its buffers.

#include <android/native_window_jni.h>
#include <jni.h>

#include <new>
#include <vector>

#include "../vulkan/hdr10plus_window.h"

namespace {

struct Output {
    ANativeWindow* window;
    vkr::Hdr10PlusWindow hdr10Plus;
};

Output* output(jlong handle) {
    return reinterpret_cast<Output*>(handle);
}

}  // namespace

extern "C" {

JNIEXPORT jlong JNICALL
Java_com_limelight_binding_video_PackedHdr10Plus_nativeOpen(JNIEnv* env, jclass, jobject surface) {
    // The Surface's own window, which eglCreateWindowSurface got too; held until nativeClose.
    ANativeWindow* window = surface != nullptr ? ANativeWindow_fromSurface(env, surface) : nullptr;
    if (window == nullptr) return 0;
    auto* opened = new (std::nothrow) Output {window, vkr::Hdr10PlusWindow(window)};
    if (opened == nullptr) ANativeWindow_release(window);
    return reinterpret_cast<jlong>(opened);
}

JNIEXPORT jint JNICALL
Java_com_limelight_binding_video_PackedHdr10Plus_nativeSet(JNIEnv* env, jclass, jlong handle, jbyteArray t35) {
    std::vector<uint8_t> blob(t35 != nullptr ? static_cast<size_t>(env->GetArrayLength(t35)) : 0);
    if (!blob.empty()) {
        env->GetByteArrayRegion(t35, 0, static_cast<jsize>(blob.size()), reinterpret_cast<jbyte*>(blob.data()));
    }
    // The window copies the blob.
    switch (output(handle)->hdr10Plus.set(blob.data(), blob.size())) {
        case vkr::Hdr10PlusResult::kUnsupported:
            return 1;  // PackedHdr10Plus.NOT_MIRRORED
        case vkr::Hdr10PlusResult::kFailed: {
            const int error = output(handle)->hdr10Plus.error();
            return error < 0 ? error : -error;
        }
        default:
            return 0;
    }
}

JNIEXPORT void JNICALL
Java_com_limelight_binding_video_PackedHdr10Plus_nativeClose(JNIEnv*, jclass, jlong handle) {
    ANativeWindow_release(output(handle)->window);
    delete output(handle);
}

}  // extern "C"
