#import <Cocoa/Cocoa.h>
#import <CoreFoundation/CoreFoundation.h>
#import <OpenGL/gl3.h>
#import <dlfcn.h>
#import <pthread.h>
#import <stdint.h>
#import <string.h>

// Mirror of Apple's MultitouchSupport.framework 64-bit MTTouch struct (96 bytes).
typedef struct {
    float x;
    float y;
} MTPoint;

typedef struct {
    MTPoint pos;
    MTPoint vel;
} MTReadout;

typedef struct {
    int32_t frame;
    double timestamp;
    int32_t identifier;
    int32_t state;
    int32_t finger_id;
    int32_t hand_id;
    MTReadout normalized;
    float size;
    int32_t zero1;
    float angle;
    float major_axis;
    float minor_axis;
    MTReadout absolute_mm;
    int32_t zero2[2];
    float density;
} MTTouch;

typedef void *MTDeviceRef;
typedef void (*MTContactCallbackFn)(MTDeviceRef device, MTTouch *touches, int32_t count, double timestamp, int32_t frame);

typedef CFArrayRef (*MTDeviceCreateListFn)(void);
typedef int32_t (*MTDeviceGetSensorSurfaceDimensionsFn)(MTDeviceRef, int32_t *, int32_t *);
typedef bool (*MTDeviceIsBuiltInFn)(MTDeviceRef);
typedef void (*MTRegisterContactFrameCallbackFn)(MTDeviceRef, MTContactCallbackFn);
typedef void (*MTUnregisterContactFrameCallbackFn)(MTDeviceRef, MTContactCallbackFn);
typedef void (*MTDeviceStartFn)(MTDeviceRef, int32_t);
typedef void (*MTDeviceStopFn)(MTDeviceRef);

// Simplified finger packet delivered to Rust.
typedef struct {
    int32_t id;
    int32_t state;
    float x;
    float y;
    float major_mm;
    float minor_mm;
    float angle_rad;
    float size;
} TVMacFinger;

typedef struct {
    float width_mm;
    float height_mm;
    int32_t device_count;
    int32_t has_builtin;
} TVMacDeviceInfo;

// Event codes forwarded to Rust.
enum {
    TV_EV_POINTER_MOVE = 1,
    TV_EV_POINTER_LEAVE = 2,
    TV_EV_POINTER_CLICK = 3,
    TV_EV_KEY = 4,
    TV_EV_RESIZE = 5,
    TV_EV_FULLSCREEN = 6,
    TV_EV_CLOSE = 7,
    TV_EV_TOUCH = 8,
};

typedef void (*TVEventCallback)(void *ctx, int32_t kind, int32_t a, int32_t b, float fx, float fy);
typedef void (*TVRenderCallback)(void *ctx, int32_t logical_w, int32_t logical_h, float scale, int32_t button_left);

// Multitouch shared state (written on HID thread, read on main thread).
#define TV_MAX_FINGERS 32
static pthread_mutex_t g_mt_lock = PTHREAD_MUTEX_INITIALIZER;
static TVMacFinger g_mt_fingers[TV_MAX_FINGERS];
static int32_t g_mt_count = 0;
static uint64_t g_mt_seq = 0;
static void *g_mt_handle = NULL;
static CFArrayRef g_mt_list = NULL;
static MTDeviceRef g_mt_devices[8];
static int32_t g_mt_device_count = 0;
static MTUnregisterContactFrameCallbackFn g_mt_unreg = NULL;
static MTDeviceStopFn g_mt_stop = NULL;

static void tv_mt_probe_list(CFArrayRef list, TVMacDeviceInfo *out_info,
                             MTDeviceGetSensorSurfaceDimensionsFn get_dims,
                             MTDeviceIsBuiltInFn is_builtin) {
    CFIndex n = CFArrayGetCount(list);
    int32_t chosen_dims = 0;
    for (CFIndex i = 0; i < n; ++i) {
        MTDeviceRef dev = (MTDeviceRef)CFArrayGetValueAtIndex(list, i);
        if (!dev) continue;
        bool builtin = is_builtin ? is_builtin(dev) : false;
        if (get_dims && (!chosen_dims || builtin)) {
            int32_t w = 0, h = 0;
            get_dims(dev, &w, &h);
            if (w > 1000 && h > 1000) {
                out_info->width_mm = (float)w / 100.0f;
                out_info->height_mm = (float)h / 100.0f;
                chosen_dims = 1;
            }
        }
        if (builtin) {
            out_info->has_builtin = 1;
        }
        out_info->device_count++;
    }
}

void tv_macos_mt_probe(TVMacDeviceInfo *out_info) {
    memset(out_info, 0, sizeof(*out_info));
    out_info->width_mm = 121.9f;
    out_info->height_mm = 74.1f;

    void *handle = g_mt_handle ? g_mt_handle : dlopen("/System/Library/PrivateFrameworks/MultitouchSupport.framework/MultitouchSupport", RTLD_LAZY);
    if (!handle) return;
    g_mt_handle = handle;

    MTDeviceCreateListFn create_list = (MTDeviceCreateListFn)dlsym(handle, "MTDeviceCreateList");
    MTDeviceGetSensorSurfaceDimensionsFn get_dims = (MTDeviceGetSensorSurfaceDimensionsFn)dlsym(handle, "MTDeviceGetSensorSurfaceDimensions");
    MTDeviceIsBuiltInFn is_builtin = (MTDeviceIsBuiltInFn)dlsym(handle, "MTDeviceIsBuiltIn");
    if (!create_list) return;

    CFArrayRef list = create_list();
    if (!list) return;
    tv_mt_probe_list(list, out_info, get_dims, is_builtin);
    CFRelease(list);
}

static TVEventCallback g_event_cb = NULL;
static TVRenderCallback g_render_cb = NULL;
static void *g_rust_ctx = NULL;
static NSView *g_active_view = NULL;

static void tv_mt_callback(MTDeviceRef device, MTTouch *touches, int32_t count, double timestamp, int32_t frame) {
    (void)device;
    (void)timestamp;
    (void)frame;
    pthread_mutex_lock(&g_mt_lock);
    int32_t out_n = 0;
    for (int32_t i = 0; i < count && out_n < TV_MAX_FINGERS; ++i) {
        MTTouch *t = &touches[i];
        // Active touch states on Apple MultitouchSupport: 3 (make/hover), 4 (touching), 5 (touching/linger).
        if (t->state < 3 || t->state > 5) {
            continue;
        }
        TVMacFinger *f = &g_mt_fingers[out_n++];
        f->id = t->identifier;
        f->state = t->state;
        f->x = t->normalized.pos.x;
        f->y = 1.0f - t->normalized.pos.y; // Convert Apple Y-up to top-down.
        f->major_mm = t->major_axis;
        f->minor_mm = t->minor_axis;
        f->angle_rad = t->angle;
        f->size = t->size;
    }
    g_mt_count = out_n;
    g_mt_seq++;
    pthread_mutex_unlock(&g_mt_lock);

    dispatch_async(dispatch_get_main_queue(), ^{
        if (g_event_cb && g_rust_ctx) {
            g_event_cb(g_rust_ctx, TV_EV_TOUCH, 0, 0, 0.0f, 0.0f);
        }
        if (g_active_view) {
            [g_active_view setNeedsDisplay:YES];
        }
    });
}

void tv_macos_mt_start(TVMacDeviceInfo *out_info) {
    memset(out_info, 0, sizeof(*out_info));
    out_info->width_mm = 121.9f;
    out_info->height_mm = 74.1f;

    g_mt_handle = dlopen("/System/Library/PrivateFrameworks/MultitouchSupport.framework/MultitouchSupport", RTLD_LAZY);
    if (!g_mt_handle) {
        return;
    }

    MTDeviceCreateListFn create_list = (MTDeviceCreateListFn)dlsym(g_mt_handle, "MTDeviceCreateList");
    MTDeviceGetSensorSurfaceDimensionsFn get_dims = (MTDeviceGetSensorSurfaceDimensionsFn)dlsym(g_mt_handle, "MTDeviceGetSensorSurfaceDimensions");
    MTDeviceIsBuiltInFn is_builtin = (MTDeviceIsBuiltInFn)dlsym(g_mt_handle, "MTDeviceIsBuiltIn");
    MTRegisterContactFrameCallbackFn reg_cb = (MTRegisterContactFrameCallbackFn)dlsym(g_mt_handle, "MTRegisterContactFrameCallback");
    g_mt_unreg = (MTUnregisterContactFrameCallbackFn)dlsym(g_mt_handle, "MTUnregisterContactFrameCallback");
    MTDeviceStartFn start_dev = (MTDeviceStartFn)dlsym(g_mt_handle, "MTDeviceStart");
    g_mt_stop = (MTDeviceStopFn)dlsym(g_mt_handle, "MTDeviceStop");

    if (!create_list || !reg_cb || !start_dev) {
        return;
    }

    CFArrayRef list = create_list();
    if (!list) {
        return;
    }

    tv_mt_probe_list(list, out_info, get_dims, is_builtin);
    CFIndex n = CFArrayGetCount(list);
    for (CFIndex i = 0; i < n && g_mt_device_count < 8; ++i) {
        MTDeviceRef dev = (MTDeviceRef)CFArrayGetValueAtIndex(list, i);
        if (!dev) continue;
        reg_cb(dev, tv_mt_callback);
        start_dev(dev, 0);
        g_mt_devices[g_mt_device_count++] = dev;
    }
    g_mt_list = list;
}

void tv_macos_mt_stop(void) {
    for (int32_t i = 0; i < g_mt_device_count; ++i) {
        if (g_mt_unreg) g_mt_unreg(g_mt_devices[i], tv_mt_callback);
        if (g_mt_stop) g_mt_stop(g_mt_devices[i]);
    }
    g_mt_device_count = 0;
    if (g_mt_list) {
        CFRelease(g_mt_list);
        g_mt_list = NULL;
    }
}

int32_t tv_macos_mt_snapshot(TVMacFinger *out_buf, int32_t max_count, uint64_t *out_seq) {
    pthread_mutex_lock(&g_mt_lock);
    int32_t n = g_mt_count < max_count ? g_mt_count : max_count;
    if (n > 0) {
        memcpy(out_buf, g_mt_fingers, (size_t)n * sizeof(TVMacFinger));
    }
    if (out_seq) {
        *out_seq = g_mt_seq;
    }
    pthread_mutex_unlock(&g_mt_lock);
    return n;
}

void *tv_macos_gl_get_proc(const char *name) {
    return dlsym(RTLD_DEFAULT, name);
}

// Offscreen OpenGL 3.2 Core context + FBO for headless smoke-test & demo recording.
typedef struct {
    void *ctx_retained;
    GLuint fbo;
    GLuint color_rb;
    int32_t width;
    int32_t height;
} TVOffscreenGL;

void *tv_macos_offscreen_create(int32_t width, int32_t height) {
    @autoreleasepool {
        NSOpenGLPixelFormatAttribute attrs[] = {
            NSOpenGLPFAAccelerated,
            NSOpenGLPFAColorSize, 24,
            NSOpenGLPFAAlphaSize, 0,
            NSOpenGLPFAOpenGLProfile, NSOpenGLProfileVersion3_2Core,
            0
        };
        NSOpenGLPixelFormat *pf = [[NSOpenGLPixelFormat alloc] initWithAttributes:attrs];
        if (!pf) return NULL;
        NSOpenGLContext *ctx = [[NSOpenGLContext alloc] initWithFormat:pf shareContext:nil];
        if (!ctx) return NULL;
        [ctx makeCurrentContext];

        GLuint fbo = 0, rb = 0;
        glGenFramebuffers(1, &fbo);
        glBindFramebuffer(GL_FRAMEBUFFER, fbo);
        glGenRenderbuffers(1, &rb);
        glBindRenderbuffer(GL_RENDERBUFFER, rb);
        glRenderbufferStorage(GL_RENDERBUFFER, GL_RGBA8, width, height);
        glFramebufferRenderbuffer(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_RENDERBUFFER, rb);
        if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) {
            glDeleteRenderbuffers(1, &rb);
            glDeleteFramebuffers(1, &fbo);
            return NULL;
        }

        TVOffscreenGL *off = (TVOffscreenGL *)calloc(1, sizeof(TVOffscreenGL));
        off->ctx_retained = (__bridge_retained void *)ctx;
        off->fbo = fbo;
        off->color_rb = rb;
        off->width = width;
        off->height = height;
        return off;
    }
}

void tv_macos_offscreen_destroy(void *ptr) {
    if (!ptr) return;
    @autoreleasepool {
        TVOffscreenGL *off = (TVOffscreenGL *)ptr;
        NSOpenGLContext *ctx = (__bridge_transfer NSOpenGLContext *)off->ctx_retained;
        [ctx makeCurrentContext];
        glDeleteRenderbuffers(1, &off->color_rb);
        glDeleteFramebuffers(1, &off->fbo);
        [NSOpenGLContext clearCurrentContext];
        ctx = nil;
        free(off);
    }
}

// Interactive AppKit NSOpenGLView + NSWindow.
@interface TVGLView : NSOpenGLView
@property (nonatomic, strong) NSTrackingArea *trackingAreaRef;
@end

@implementation TVGLView

- (BOOL)isOpaque {
    return YES;
}

- (BOOL)acceptsFirstResponder {
    return YES;
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.trackingAreaRef) {
        [self removeTrackingArea:self.trackingAreaRef];
    }
    NSTrackingAreaOptions opts = NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited |
                                 NSTrackingActiveAlways | NSTrackingInVisibleRect;
    self.trackingAreaRef = [[NSTrackingArea alloc] initWithRect:self.bounds options:opts owner:self userInfo:nil];
    [self addTrackingArea:self.trackingAreaRef];
}

- (NSPoint)topLeftPoint:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    return NSMakePoint(p.x, self.bounds.size.height - p.y);
}

- (void)mouseMoved:(NSEvent *)event {
    NSPoint p = [self topLeftPoint:event];
    if (g_event_cb && g_rust_ctx) {
        g_event_cb(g_rust_ctx, TV_EV_POINTER_MOVE, 0, 0, (float)p.x, (float)p.y);
    }
}

- (void)mouseDragged:(NSEvent *)event {
    [self mouseMoved:event];
}

- (void)mouseExited:(NSEvent *)event {
    (void)event;
    if (g_event_cb && g_rust_ctx) {
        g_event_cb(g_rust_ctx, TV_EV_POINTER_LEAVE, 0, 0, 0.0f, 0.0f);
    }
}

- (void)mouseDown:(NSEvent *)event {
    NSPoint p = [self topLeftPoint:event];
    if (g_event_cb && g_rust_ctx) {
        g_event_cb(g_rust_ctx, TV_EV_POINTER_CLICK, 0, 0, (float)p.x, (float)p.y);
    }
    [self setNeedsDisplay:YES];
}

- (void)mouseUp:(NSEvent *)event {
    (void)event;
    [self setNeedsDisplay:YES];
}

- (void)keyDown:(NSEvent *)event {
    NSString *chars = [event charactersIgnoringModifiers];
    int32_t key_char = 0;
    if (chars.length > 0) {
        key_char = (int32_t)[chars characterAtIndex:0];
    }
    if ((event.modifierFlags & NSEventModifierFlagCommand) != 0) {
        if (key_char == ',' && g_event_cb && g_rust_ctx) {
            g_event_cb(g_rust_ctx, TV_EV_KEY, (int32_t)event.keyCode, ',', 0.0f, 0.0f);
            [self setNeedsDisplay:YES];
        }
        return;
    }
    if (g_event_cb && g_rust_ctx) {
        g_event_cb(g_rust_ctx, TV_EV_KEY, (int32_t)event.keyCode, key_char, 0.0f, 0.0f);
    }
    [self setNeedsDisplay:YES];
}

- (void)reshape {
    [super reshape];
    [[self openGLContext] update];
    if (g_event_cb && g_rust_ctx) {
        NSRect b = self.bounds;
        CGFloat scale = self.window ? self.window.backingScaleFactor : 1.0;
        g_event_cb(g_rust_ctx, TV_EV_RESIZE, (int32_t)b.size.width, (int32_t)b.size.height, (float)scale, 0.0f);
    }
}

- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    NSOpenGLContext *ctx = [self openGLContext];
    [ctx makeCurrentContext];
    NSRect b = self.bounds;
    CGFloat scale = self.window ? self.window.backingScaleFactor : 1.0;
    int32_t clicked = ([NSEvent pressedMouseButtons] & 1) ? 1 : 0;
    if (g_render_cb && g_rust_ctx) {
        g_render_cb(g_rust_ctx, (int32_t)b.size.width, (int32_t)b.size.height, (float)scale, clicked);
    }
    [ctx flushBuffer];
}

@end

@interface TVWindowDelegate : NSObject <NSWindowDelegate, NSApplicationDelegate>
@end

@implementation TVWindowDelegate
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {
    (void)sender;
    return YES;
}

- (void)windowWillClose:(NSNotification *)notification {
    (void)notification;
    if (g_event_cb && g_rust_ctx) {
        g_event_cb(g_rust_ctx, TV_EV_CLOSE, 0, 0, 0.0f, 0.0f);
    }
    [NSApp stop:nil];
}

- (void)windowDidEnterFullScreen:(NSNotification *)notification {
    (void)notification;
    if (g_event_cb && g_rust_ctx) {
        g_event_cb(g_rust_ctx, TV_EV_FULLSCREEN, 1, 0, 0.0f, 0.0f);
    }
}

- (void)windowDidExitFullScreen:(NSNotification *)notification {
    (void)notification;
    if (g_event_cb && g_rust_ctx) {
        g_event_cb(g_rust_ctx, TV_EV_FULLSCREEN, 0, 0, 0.0f, 0.0f);
    }
}
@end

static NSWindow *g_window = NULL;
static TVWindowDelegate *g_delegate = NULL;
static NSTimer *g_anim_timer = NULL;

void tv_macos_request_redraw(void) {
    if (g_active_view) {
        [g_active_view setNeedsDisplay:YES];
    }
}

void tv_macos_toggle_fullscreen(void) {
    if (g_window) {
        [g_window toggleFullScreen:nil];
    }
}

void tv_macos_quit(void) {
    [NSApp stop:nil];
    NSEvent *wake = [NSEvent otherEventWithType:NSEventTypeApplicationDefined
                                       location:NSZeroPoint
                                  modifierFlags:0
                                      timestamp:0
                                   windowNumber:0
                                        context:nil
                                        subtype:0
                                          data1:0
                                          data2:0];
    [NSApp postEvent:wake atStart:YES];
}

void tv_macos_set_animating(int32_t active) {
    if (active && !g_anim_timer) {
        g_anim_timer = [NSTimer scheduledTimerWithTimeInterval:(1.0 / 60.0)
                                                       repeats:YES
                                                         block:^(NSTimer *timer) {
            (void)timer;
            if (g_active_view) {
                [g_active_view setNeedsDisplay:YES];
            }
        }];
    } else if (!active && g_anim_timer) {
        [g_anim_timer invalidate];
        g_anim_timer = nil;
    }
}

int32_t tv_macos_run_window(
    const char *title_utf8,
    int32_t width,
    int32_t height,
    void *rust_ctx,
    TVEventCallback event_cb,
    TVRenderCallback render_cb,
    void (*init_gl_cb)(void *ctx, int32_t w, int32_t h, float scale)
) {
    @autoreleasepool {
        g_rust_ctx = rust_ctx;
        g_event_cb = event_cb;
        g_render_cb = render_cb;

        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];

        // Standard macOS App & Window menus so Cmd+Q, Cmd+H, Cmd+W, Cmd+M work natively.
        NSMenu *menubar = [[NSMenu alloc] init];
        NSMenuItem *appItem = [[NSMenuItem alloc] init];
        [menubar addItem:appItem];
        NSMenu *appMenu = [[NSMenu alloc] initWithTitle:@"Trackpad Viz"];
        [appMenu addItemWithTitle:@"Hide Trackpad Viz"
                           action:@selector(hide:)
                    keyEquivalent:@"h"];
        NSMenuItem *hideOthers = [appMenu addItemWithTitle:@"Hide Others"
                                                    action:@selector(hideOtherApplications:)
                                             keyEquivalent:@"h"];
        hideOthers.keyEquivalentModifierMask = NSEventModifierFlagOption | NSEventModifierFlagCommand;
        [appMenu addItemWithTitle:@"Show All"
                           action:@selector(unhideAllApplications:)
                    keyEquivalent:@""];
        [appMenu addItem:[NSMenuItem separatorItem]];
        [appMenu addItemWithTitle:@"Quit Trackpad Viz"
                           action:@selector(terminate:)
                    keyEquivalent:@"q"];
        [appItem setSubmenu:appMenu];

        NSMenuItem *windowItem = [[NSMenuItem alloc] init];
        [menubar addItem:windowItem];
        NSMenu *windowMenu = [[NSMenu alloc] initWithTitle:@"Window"];
        [windowMenu addItemWithTitle:@"Close"
                              action:@selector(performClose:)
                       keyEquivalent:@"w"];
        [windowMenu addItemWithTitle:@"Minimize"
                              action:@selector(performMiniaturize:)
                       keyEquivalent:@"m"];
        [windowMenu addItemWithTitle:@"Zoom"
                              action:@selector(performZoom:)
                       keyEquivalent:@""];
        [windowItem setSubmenu:windowMenu];
        [NSApp setWindowsMenu:windowMenu];
        [NSApp setMainMenu:menubar];

        NSOpenGLPixelFormatAttribute attrs[] = {
            NSOpenGLPFADoubleBuffer,
            NSOpenGLPFAAccelerated,
            NSOpenGLPFAColorSize, 24,
            NSOpenGLPFAAlphaSize, 0,
            NSOpenGLPFAOpenGLProfile, NSOpenGLProfileVersion3_2Core,
            0
        };
        NSOpenGLPixelFormat *pf = [[NSOpenGLPixelFormat alloc] initWithAttributes:attrs];
        if (!pf) {
            return -1;
        }

        NSRect frame = NSMakeRect(0, 0, width, height);
        NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                                  NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable;
        NSWindow *win = [[NSWindow alloc] initWithContentRect:frame
                                                    styleMask:style
                                                      backing:NSBackingStoreBuffered
                                                        defer:NO];
        win.title = [NSString stringWithUTF8String:title_utf8];
        win.minSize = NSMakeSize(320, 240);
        win.opaque = YES;
        win.backgroundColor = [NSColor blackColor];
        win.collectionBehavior = NSWindowCollectionBehaviorFullScreenPrimary;
        [win center];

        TVWindowDelegate *delegate = [[TVWindowDelegate alloc] init];
        g_delegate = delegate;
        NSApp.delegate = delegate;
        win.delegate = delegate;

        TVGLView *view = [[TVGLView alloc] initWithFrame:frame pixelFormat:pf];
        [view setWantsBestResolutionOpenGLSurface:YES];
        win.contentView = view;
        [win makeFirstResponder:view];
        [win setAcceptsMouseMovedEvents:YES];

        // VSync on swap.
        GLint swap_int = 1;
        [[view openGLContext] setValues:&swap_int forParameter:NSOpenGLContextParameterSwapInterval];
        [[view openGLContext] makeCurrentContext];

        g_window = win;
        g_active_view = view;

        CGFloat scale = win.backingScaleFactor > 0.0 ? win.backingScaleFactor : 1.0;
        if (init_gl_cb) {
            init_gl_cb(rust_ctx, width, height, (float)scale);
        }

        [win makeKeyAndOrderFront:nil];
        [NSApp activateIgnoringOtherApps:YES];
        [view setNeedsDisplay:YES];
        [NSApp run];

        tv_macos_set_animating(0);
        g_active_view = nil;
        g_window = nil;
        g_delegate = nil;
        g_rust_ctx = NULL;
        g_event_cb = NULL;
        g_render_cb = NULL;
        (void)delegate;
        return 0;
    }
}
