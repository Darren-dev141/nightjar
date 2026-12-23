// WrittenTimes.java's native side: asks the system when one of the stream's pictures was written.
// The Java transaction goes along with the next picture; its answer names that picture's fence.

#include <dlfcn.h>
#include <jni.h>

#include "written_time.h"

// android/surface_control.h's types; the app's native code is built for API 25.
struct ASurfaceControl;
struct ASurfaceTransaction;
struct ASurfaceTransactionStats;

namespace {

using FromJava = ASurfaceTransaction* (*)(JNIEnv*, jobject);
using OnComplete = void (*)(void*, ASurfaceTransactionStats*);
using SetOnComplete = void (*)(ASurfaceTransaction*, void*, OnComplete);
using GetLatchTime = int64_t (*)(ASurfaceTransactionStats*);
using GetSurfaces = void (*)(ASurfaceTransactionStats*, ASurfaceControl***, size_t*);
using GetAcquireTime = int64_t (*)(ASurfaceTransactionStats*, ASurfaceControl*);
using ReleaseSurfaces = void (*)(ASurfaceControl**);

template <typename Function>
Function find(const char* name) {
    void* library = dlopen("libandroid.so", RTLD_NOW | RTLD_LOCAL);
    return library != nullptr ? reinterpret_cast<Function>(dlsym(library, name)) : nullptr;
}

// Looked up while the library loads, as in window_dataspace_jni.cpp. fromJava is API 34, the rest 29.
const auto fromJava = find<FromJava>("ASurfaceTransaction_fromJava");
const auto setOnComplete = find<SetOnComplete>("ASurfaceTransaction_setOnComplete");
const auto getLatchTime = find<GetLatchTime>("ASurfaceTransactionStats_getLatchTime");
const auto getSurfaces = find<GetSurfaces>("ASurfaceTransactionStats_getASurfaceControls");
const auto getAcquireTime = find<GetAcquireTime>("ASurfaceTransactionStats_getAcquireTime");
const auto releaseSurfaces = find<ReleaseSurfaces>("ASurfaceTransactionStats_releaseASurfaceControls");

nwt::Answers answers;

// A binder thread. getAcquireTime waits for a fence that is still open, a few ms at most: the
// picture is on its way to the screen by now.
void onComplete(void* context, ASurfaceTransactionStats* stats) {
    const int64_t written = nwt::writtenTime<ASurfaceTransactionStats, ASurfaceControl>(
            stats, getSurfaces, getAcquireTime, releaseSurfaces);
    answers.add({static_cast<int64_t>(reinterpret_cast<intptr_t>(context)), written, getLatchTime(stats)});
}

}  // namespace

extern "C" {

JNIEXPORT jboolean JNICALL
Java_com_limelight_binding_video_WrittenTimes_nativeAsk(JNIEnv* env, jclass, jobject transaction, jint id) {
    if (fromJava == nullptr || setOnComplete == nullptr || getLatchTime == nullptr || getSurfaces == nullptr ||
            getAcquireTime == nullptr || releaseSurfaces == nullptr || transaction == nullptr) {
        return JNI_FALSE;
    }
    ASurfaceTransaction* native = fromJava(env, transaction);
    if (native == nullptr) return JNI_FALSE;
    setOnComplete(native, reinterpret_cast<void*>(static_cast<intptr_t>(id)), onComplete);
    return JNI_TRUE;
}

// The oldest answer: the id, when the picture was written (written_time.h), when the system took it.
JNIEXPORT jboolean JNICALL
Java_com_limelight_binding_video_WrittenTimes_nativePoll(JNIEnv* env, jclass, jlongArray out) {
    nwt::Answer answer {};
    if (out == nullptr || env->GetArrayLength(out) < 3 || !answers.take(&answer)) return JNI_FALSE;
    const jlong values[3] = {answer.id, answer.written, answer.taken};
    env->SetLongArrayRegion(out, 0, 3, values);
    return JNI_TRUE;
}

}  // extern "C"
