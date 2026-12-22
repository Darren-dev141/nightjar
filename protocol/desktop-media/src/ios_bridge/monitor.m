// iPhone and iPad: a window of our own on a connected monitor or TV (a cable or AirPlay). iOS offers a
// full-screen scene for the display that takes no input. Without a window in it iOS mirrors the
// device, so the window is there only while a stream shows its picture on it. The picture comes as a
// Metal texture and is copied into the window's CAMetalLayer. Public UIKit and Metal only:
//   iOS 16   UIWindowSceneSessionRoleExternalDisplayNonInteractive, EDR headroom and layers
//   iOS 27   UISceneAccessory (before it the scene comes by itself, from it only once registered),
//            -[UIWindowScene displayLinkWithTarget:selector:]
// Main thread only. Compiled with `-fobjc-arc -Wall -Werror`.

#import <TargetConditionals.h>
#if TARGET_OS_IPHONE && !TARGET_OS_TV

#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#import <UIKit/UIKit.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>

typedef struct {
    uint64_t scene;
    uint32_t width;
    uint32_t height;
    float max_fps;
    float edr_current;
    float edr_potential;
    bool foreground;
    bool attached;
    bool app_window_on_it;
} NJIosMonitorInfo;

typedef void (*NJMonitorTick)(void *context);

// The layer is this view's own, so it always covers the monitor.
@interface NJMonitorView : UIView
@end
@implementation NJMonitorView
+ (Class)layerClass {
    return [CAMetalLayer class];
}
@end

@interface NJMonitorController : UIViewController
@end
@implementation NJMonitorController
- (void)loadView {
    self.view = [[NJMonitorView alloc] initWithFrame:CGRectZero];
    self.view.backgroundColor = UIColor.blackColor;
    self.view.userInteractionEnabled = NO;
}
@end

// For the scene accessory of iOS 27. The window is attached by nj_ios_monitor_show, not here.
@interface NJMonitorSceneDelegate : UIResponder <UIWindowSceneDelegate>
@end
@implementation NJMonitorSceneDelegate
@end

// Pictures handed to the monitor that it has not shown yet. An object of its own, so a late answer
// for a window that is gone does not count for the next one. Each picture on its way holds it, so as
// many are alive as layers whose pictures the system has not let go, with the one in use.
static _Atomic uint32_t g_queues = 0;

@interface NJMonitorQueue : NSObject {
@public
    _Atomic uint32_t waiting;
}
@end
@implementation NJMonitorQueue
- (instancetype)init {
    self = [super init];
    if (self) {
        atomic_fetch_add(&g_queues, 1);
    }
    return self;
}
- (void)dealloc {
    atomic_fetch_sub(&g_queues, 1);
}
@end

static NJMonitorTick g_tick = NULL;
static void *g_tick_context = NULL;

@interface NJMonitorClock : NSObject
- (void)tick:(CADisplayLink *)link;
@end
@implementation NJMonitorClock
- (void)tick:(CADisplayLink *)link {
    (void)link;
    if (g_tick) {
        g_tick(g_tick_context);
    }
}
@end

static UIWindow *g_window = nil;
static NJMonitorQueue *g_queue = nil;
static CADisplayLink *g_link = nil;

static bool nj_monitor_is_ours(UIScene *scene) {
    return [scene isKindOfClass:[UIWindowScene class]] && scene.activationState != UISceneActivationStateUnattached &&
        [scene.session.role isEqualToString:UIWindowSceneSessionRoleExternalDisplayNonInteractive];
}

// The scene of the monitor: the one that has our window, else any. `connectedScenes` has no order.
static UIWindowScene *nj_monitor_scene(void) {
    UIWindowScene *found = nil;
    for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
        if (!nj_monitor_is_ours(scene)) {
            continue;
        }
        if (g_window && g_window.windowScene == scene) {
            return (UIWindowScene *)scene;
        }
        found = (UIWindowScene *)scene;
    }
    return found;
}

static CGSize nj_monitor_pixels(UIScreen *screen) {
    CGSize size = screen.currentMode ? screen.currentMode.size : CGSizeZero;
    return size.width >= 1.0 && size.height >= 1.0 ? size : screen.nativeBounds.size;
}

#if __IPHONE_OS_VERSION_MAX_ALLOWED >= 270000
static UISceneAccessoryRegistration *g_registration API_AVAILABLE(ios(27.0)) = nil;
static __weak UIViewController *g_registered_on = nil;
#endif

// Says whether a monitor is wanted now. Before iOS 27 the scene is there whether wanted or not.
void nj_ios_monitor_want(void *ui_window, bool want) {
#if __IPHONE_OS_VERSION_MAX_ALLOWED >= 270000
    if (@available(iOS 27.0, *)) {
        @autoreleasepool {
            UIWindow *window = (__bridge UIWindow *)ui_window;
            UIViewController *controller = window.rootViewController;
            // Only the app's own scene may ask, and only from the device's screen: a window that Stage
            // Manager put on the monitor keeps the stream, and a second scene would cover it.
            UIWindowScene *own = window.windowScene;
            want = want && [own.session.role isEqualToString:UIWindowSceneSessionRoleApplication] &&
                own.screen == UIScreen.mainScreen;
            if (g_registration && g_registered_on != controller) {
                // The app's window was made anew: the registration went with the old controller.
                [g_registered_on unregisterSceneAccessory:g_registration];
                g_registration = nil;
            }
            if (!g_registration) {
                if (!want || !controller) {
                    return;
                }
                UISceneConfiguration *configuration = [[UISceneConfiguration alloc]
                    initWithName:nil
                     sessionRole:UIWindowSceneSessionRoleExternalDisplayNonInteractive];
                configuration.delegateClass = [NJMonitorSceneDelegate class];
                g_registration = [controller registerSceneAccessory:
                    [UISceneAccessory externalNonInteractiveSceneAccessoryWithConfiguration:configuration]];
                g_registered_on = controller;
            }
            if (g_registration.enabled != want) {
                g_registration.enabled = want;
            }
        }
    }
#else
    (void)ui_window;
    (void)want;
#endif
}

// Whether iOS could show the registered content on a monitor now.
bool nj_ios_monitor_available(void) {
#if __IPHONE_OS_VERSION_MAX_ALLOWED >= 270000
    if (@available(iOS 27.0, *)) {
        return g_registration.available;
    }
#endif
    return false;
}

bool nj_ios_monitor_read(void *ui_window, NJIosMonitorInfo *out) {
    static __weak UIWindowScene *last = nil;
    static uint64_t count = 0;
    if (!out) {
        return false;
    }
    memset(out, 0, sizeof(*out));
    @autoreleasepool {
        UIWindowScene *scene = nj_monitor_scene();
        UIScreen *screen = scene.screen;
        if (!screen) {
            return false;
        }
        if (scene != last) {
            last = scene;
            count++;
        }
        CGSize size = nj_monitor_pixels(screen);
        out->scene = count;
        out->width = (uint32_t)size.width;
        out->height = (uint32_t)size.height;
        out->max_fps = (float)screen.maximumFramesPerSecond;
        out->edr_current = (float)screen.currentEDRHeadroom;
        out->edr_potential = (float)screen.potentialEDRHeadroom;
        out->foreground = scene.activationState == UISceneActivationStateForegroundActive ||
            scene.activationState == UISceneActivationStateForegroundInactive;
        out->attached = g_window && g_window.windowScene == scene;
        out->app_window_on_it = ui_window && ((__bridge UIWindow *)ui_window).windowScene.screen == screen;
        return true;
    }
}

// Takes our window away; iOS mirrors the device again.
void nj_ios_monitor_hide(void) {
    @autoreleasepool {
        [g_link invalidate];
        g_link = nil;
        g_queue = nil;
        if (g_window) {
            g_window.hidden = YES;
            g_window.rootViewController = nil;
            g_window.windowScene = nil;
            g_window = nil;
        }
    }
}

static void nj_monitor_start_clock(UIWindowScene *scene) {
    NJMonitorClock *clock = [NJMonitorClock new];
    CADisplayLink *link = nil;
#if __IPHONE_OS_VERSION_MAX_ALLOWED >= 270000
    if (@available(iOS 27.0, *)) {
        link = [scene displayLinkWithTarget:clock selector:@selector(tick:)];
    } else
#endif
    {
        link = [scene.screen displayLinkWithTarget:clock selector:@selector(tick:)];
    }
    float most = (float)scene.screen.maximumFramesPerSecond;
    if (most > 60.0f) {
        link.preferredFrameRateRange = CAFrameRateRangeMake(60.0f, most, most);
    }
    // The mode SDL's own link runs in: neither runs the app inside a system dialog's loop.
    [link addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSDefaultRunLoopMode];
    g_link = link;
}

// A layer that has all its pictures, and a count of its own.
static void nj_monitor_fit(UIScreen *screen) {
    g_queue = [NJMonitorQueue new];
    CAMetalLayer *layer = (CAMetalLayer *)g_window.rootViewController.view.layer;
    layer.opaque = YES;
    layer.framebufferOnly = NO;
    layer.contentsScale = screen.nativeScale;
    layer.drawableSize = nj_monitor_pixels(screen);
}

// Puts our window, black, on the monitor, or fits it to the monitor's new size.
bool nj_ios_monitor_show(void) {
    @autoreleasepool {
        UIWindowScene *scene = nj_monitor_scene();
        UIScreen *screen = scene.screen;
        if (!screen) {
            return false;
        }
        if (g_window && g_window.windowScene != scene) {
            nj_ios_monitor_hide();
        }
        // A TV gets every pixel; the default may shrink the picture to stay clear of its edges.
        screen.overscanCompensation = UIScreenOverscanCompensationNone;
        if (!g_window) {
            UIWindow *window = [[UIWindow alloc] initWithWindowScene:scene];
            window.backgroundColor = UIColor.blackColor;
            window.rootViewController = [NJMonitorController new];
            g_window = window;
            // Shown, not made key: the keys belong to the device's window.
            window.hidden = NO;
        }
        [g_link invalidate];
        nj_monitor_start_clock(scene);
        nj_monitor_fit(screen);
        return true;
    }
}

// Gives the window a new layer. One whose pictures the monitor keeps, asleep, has none left, and
// nextDrawable would wait up to a second for it on the main thread. False while the system still keeps
// pictures of `most` layers, this one among them: another would only take more memory.
bool nj_ios_monitor_renew(uint32_t most) {
    @autoreleasepool {
        UIScreen *screen = g_window.windowScene.screen;
        if (!screen || atomic_load(&g_queues) >= most) {
            return false;
        }
        g_window.rootViewController = [NJMonitorController new];
        [g_window layoutIfNeeded];
        nj_monitor_fit(screen);
        return true;
    }
}

void *nj_ios_monitor_window(void) {
    return (__bridge void *)g_window;
}

void nj_ios_monitor_set_tick(NJMonitorTick tick, void *context) {
    g_tick = tick;
    g_tick_context = context;
}

uint32_t nj_ios_monitor_waiting(void) {
    NJMonitorQueue *queue = g_queue;
    return queue ? atomic_load(&queue->waiting) : 0;
}

// Copies `texture` to the monitor, after everything committed to `queue` before. `linear`: the
// texture holds extended linear sRGB (1.0 is white), else sRGB. The caller asks
// nj_ios_monitor_waiting first and renews the layer of a monitor that sleeps, which keeps nextDrawable
// from waiting.
bool nj_ios_monitor_present(void *command_queue, void *metal_texture, bool linear) {
    @autoreleasepool {
        id<MTLCommandQueue> commands = (__bridge id<MTLCommandQueue>)command_queue;
        id<MTLTexture> texture = (__bridge id<MTLTexture>)metal_texture;
        CAMetalLayer *layer = (CAMetalLayer *)g_window.rootViewController.view.layer;
        if (!commands || !texture || !layer) {
            return false;
        }
        if (layer.device != texture.device || layer.pixelFormat != texture.pixelFormat || !layer.colorspace) {
            CGColorSpaceRef space =
                CGColorSpaceCreateWithName(linear ? kCGColorSpaceExtendedLinearSRGB : kCGColorSpaceSRGB);
            layer.device = texture.device;
            layer.pixelFormat = texture.pixelFormat;
            layer.wantsExtendedDynamicRangeContent = linear;
            layer.colorspace = space;
            CGColorSpaceRelease(space);
        }
        CGSize size = CGSizeMake(texture.width, texture.height);
        if (!CGSizeEqualToSize(layer.drawableSize, size)) {
            layer.drawableSize = size;
        }
        id<CAMetalDrawable> drawable = [layer nextDrawable];
        id<MTLTexture> target = drawable.texture;
        if (!target || target.width != texture.width || target.height != texture.height) {
            return false;
        }
        id<MTLCommandBuffer> buffer = [commands commandBuffer];
        id<MTLBlitCommandEncoder> blit = [buffer blitCommandEncoder];
        if (!blit) {
            return false;
        }
        buffer.label = @"Nightjar monitor";
        [blit copyFromTexture:texture toTexture:target];
        [blit endEncoding];
        NJMonitorQueue *queue = g_queue;
        atomic_fetch_add(&queue->waiting, 1);
#if TARGET_OS_SIMULATOR
        // The Simulator's drawables do not say when they were shown.
        [buffer addCompletedHandler:^(id<MTLCommandBuffer> done) {
            (void)done;
            atomic_fetch_sub(&queue->waiting, 1);
        }];
#else
        [drawable addPresentedHandler:^(id<MTLDrawable> shown) {
            (void)shown;
            atomic_fetch_sub(&queue->waiting, 1);
        }];
#endif
        [buffer presentDrawable:drawable];
        [buffer commit];
        return true;
    }
}

#endif // TARGET_OS_IPHONE && !TARGET_OS_TV
