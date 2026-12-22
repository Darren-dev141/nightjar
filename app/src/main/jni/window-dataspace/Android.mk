# Android.mk for the window calls outside the renderers' own libraries, on every ABI: the dataspace
# probe (WindowDataspace.java) and HDR10+ of packed 4:4:4 (PackedHdr10Plus.java).
LOCAL_PATH := $(call my-dir)

include $(CLEAR_VARS)
LOCAL_MODULE := window-dataspace
LOCAL_SRC_FILES := window_dataspace_jni.cpp hdr10plus_surface_jni.cpp
LOCAL_CPPFLAGS := -std=c++17 -Wall -Wextra -fno-exceptions -fno-rtti
# The API 28 dataspace calls are looked up at run time.
LOCAL_LDLIBS := -landroid -ldl
include $(BUILD_SHARED_LIBRARY)
