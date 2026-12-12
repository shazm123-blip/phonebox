#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <pthread.h>
#import <stdatomic.h>
#import <stdint.h>

typedef void (*PbMenuClickFn)(void *ctx, int32_t tag);
typedef void (*PbMenuRefreshFn)(void *ctx);
typedef int32_t (*PbMenuTerminateFn)(void *ctx);
typedef void (*PbMenuReopenFn)(void *ctx);

typedef struct {
    const char *version_title;
    const char *initial_phone_title;
    int32_t in_bundle;
    void *ctx;
    PbMenuClickFn on_click;
    PbMenuRefreshFn on_refresh;
    PbMenuTerminateFn on_terminate;
    PbMenuReopenFn on_reopen;
} PbMenuBarConfig;

enum {
    PB_TAG_VERSION = 0,
    PB_TAG_PHONE = 1,
    PB_TAG_SETTINGS = 2,
    PB_TAG_RESTART = 3,
    PB_TAG_LOG = 4,
    PB_TAG_CONFIG_DIR = 5,
    PB_TAG_LOGIN = 6,
    PB_TAG_QUIT = 7,
};

@interface PBMenuController : NSObject <NSApplicationDelegate, NSMenuDelegate>
@property (nonatomic, assign) PbMenuBarConfig cfg;
@property (nonatomic, strong) NSMenu *menu;
@property (nonatomic, strong) NSStatusItem *statusItem;
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NSMenuItem *> *itemsByTag;
@property (nonatomic, strong) dispatch_group_t inflightGroup;
@property (nonatomic, assign) BOOL stopped;
@end

static PBMenuController *g_controller = nil;
static _Atomic int32_t g_stop_requested = 0;

@implementation PBMenuController

- (void)menuWillOpen:(NSMenu *)menu {
    (void)menu;
    if (self.cfg.on_refresh != NULL) {
        self.cfg.on_refresh(self.cfg.ctx);
    }
}

- (void)menuClicked:(id)sender {
    if (self.stopped || ![sender isKindOfClass:[NSMenuItem class]]) {
        return;
    }
    int32_t tag = (int32_t)[(NSMenuItem *)sender tag];
    PbMenuClickFn fn = self.cfg.on_click;
    void *ctx = self.cfg.ctx;
    dispatch_group_t grp = self.inflightGroup;
    if (fn != NULL && grp != nil) {
        dispatch_group_async(grp, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            fn(ctx, tag);
        });
    }
}

- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender {
    (void)sender;
    if (self.cfg.on_terminate != NULL) {
        int32_t reply = self.cfg.on_terminate(self.cfg.ctx);
        return reply == 0 ? NSTerminateCancel : NSTerminateNow;
    }
    return NSTerminateNow;
}

- (BOOL)applicationShouldHandleReopen:(NSApplication *)sender hasVisibleWindows:(BOOL)flag {
    (void)sender;
    (void)flag;
    if (self.stopped) {
        return NO;
    }
    PbMenuReopenFn fn = self.cfg.on_reopen;
    void *ctx = self.cfg.ctx;
    dispatch_group_t grp = self.inflightGroup;
    if (fn != NULL && grp != nil) {
        dispatch_group_async(grp, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            fn(ctx);
        });
    }
    return NO;
}

- (void)stopMenuBar:(id)sender {
    (void)sender;
    if (self.stopped) {
        return;
    }
    self.stopped = YES;
    if (self.menu != nil) {
        [self.menu cancelTracking];
    }
    [NSApp stop:nil];
    // Post a synthetic application-defined event so -[NSApplication run] wakes immediately.
    NSEvent *wake = [NSEvent otherEventWithType:NSEventTypeApplicationDefined
                                       location:NSZeroPoint
                                  modifierFlags:0
                                      timestamp:0
                                   windowNumber:0
                                        context:nil
                                        subtype:0
                                          data1:0
                                          data2:0];
    if (wake != nil) {
        [NSApp postEvent:wake atStart:YES];
    }
}

@end

int32_t pb_menubar_can_run(void) {
    if (pthread_main_np() == 0) {
        return 0;
    }
    CFDictionaryRef session = CGSessionCopyCurrentDictionary();
    if (session == NULL) {
        return 0;
    }
    CFRelease(session);
    return 1;
}

void pb_menubar_update_item(int32_t tag, const char *title_utf8, int32_t checked, int32_t enabled) {
    PBMenuController *ctrl = g_controller;
    if (ctrl == nil) {
        return;
    }
    NSMenuItem *item = ctrl.itemsByTag[@(tag)];
    if (item == nil) {
        return;
    }
    if (title_utf8 != NULL) {
        NSString *s = [NSString stringWithUTF8String:title_utf8];
        if (s != nil && ![item.title isEqualToString:s]) {
            item.title = s;
        }
    }
    if (checked >= 0) {
        item.state = checked ? NSControlStateValueOn : NSControlStateValueOff;
    }
    if (enabled >= 0) {
        item.enabled = enabled ? YES : NO;
    }
}

void pb_menubar_stop(void) {
    atomic_store(&g_stop_requested, 1);
    PBMenuController *ctrl = g_controller;
    if (ctrl == nil) {
        return;
    }
    NSArray<NSRunLoopMode> *modes = @[
        NSDefaultRunLoopMode,
        NSEventTrackingRunLoopMode,
        NSModalPanelRunLoopMode,
    ];
    [ctrl performSelectorOnMainThread:@selector(stopMenuBar:)
                           withObject:nil
                        waitUntilDone:NO
                                modes:modes];
}

static NSMenuItem *pb_add_item(
    NSMenu *menu,
    PBMenuController *ctrl,
    int32_t tag,
    NSString *title,
    BOOL clickable,
    NSString *keyEquiv
) {
    SEL action = clickable ? @selector(menuClicked:) : NULL;
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:title
                                                  action:action
                                           keyEquivalent:keyEquiv ?: @""];
    item.tag = tag;
    if (clickable) {
        item.target = ctrl;
    } else {
        item.enabled = NO;
    }
    [menu addItem:item];
    ctrl.itemsByTag[@(tag)] = item;
    return item;
}

void pb_menubar_run(const PbMenuBarConfig *cfg) {
    if (cfg == NULL) {
        return;
    }
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];

        PBMenuController *ctrl = [[PBMenuController alloc] init];
        ctrl.cfg = *cfg;
        ctrl.itemsByTag = [NSMutableDictionary dictionary];
        ctrl.inflightGroup = dispatch_group_create();
        g_controller = ctrl;

        [app setDelegate:ctrl];

        NSMenu *menu = [[NSMenu alloc] init];
        [menu setAutoenablesItems:NO];
        [menu setDelegate:ctrl];
        ctrl.menu = menu;

        NSString *verTitle = cfg->version_title
            ? [NSString stringWithUTF8String:cfg->version_title]
            : @"PhoneBox";
        NSString *phoneTitle = cfg->initial_phone_title
            ? [NSString stringWithUTF8String:cfg->initial_phone_title]
            : @"Waiting for a phone…";

        pb_add_item(menu, ctrl, PB_TAG_VERSION, verTitle, NO, @"");
        pb_add_item(menu, ctrl, PB_TAG_PHONE, phoneTitle, NO, @"");
        [menu addItem:[NSMenuItem separatorItem]];
        pb_add_item(menu, ctrl, PB_TAG_SETTINGS, @"Open Settings", YES, @",");
        [menu addItem:[NSMenuItem separatorItem]];
        pb_add_item(menu, ctrl, PB_TAG_RESTART, @"Restart Agent", YES, @"");
        [menu addItem:[NSMenuItem separatorItem]];
        pb_add_item(menu, ctrl, PB_TAG_LOG, @"Show Log", YES, @"");
        pb_add_item(menu, ctrl, PB_TAG_CONFIG_DIR, @"Open Config Folder", YES, @"");
        pb_add_item(menu, ctrl, PB_TAG_LOGIN, @"Start at Login", cfg->in_bundle != 0, @"");
        [menu addItem:[NSMenuItem separatorItem]];
        pb_add_item(menu, ctrl, PB_TAG_QUIT, @"Quit PhoneBox", YES, @"q");

        NSStatusBar *bar = [NSStatusBar systemStatusBar];
        NSStatusItem *statusItem = [bar statusItemWithLength:NSVariableStatusItemLength];
        ctrl.statusItem = statusItem;

        NSStatusBarButton *button = statusItem.button;
        NSImage *img = [NSImage imageWithSystemSymbolName:@"iphone"
                                 accessibilityDescription:@"PhoneBox"];
        if (img != nil) {
            [img setTemplate:YES];
            button.image = img;
        } else {
            button.title = @"PhoneBox";
        }
        statusItem.menu = menu;

        // Initial dynamic state refresh before first open.
        if (cfg->on_refresh != NULL) {
            cfg->on_refresh(cfg->ctx);
        }

        @try {
            if (atomic_load(&g_stop_requested) == 0) {
                [app run];
            }
        } @finally {
            ctrl.stopped = YES;
            [menu setDelegate:nil];
            [app setDelegate:nil];
            [bar removeStatusItem:statusItem];
            g_controller = nil;
            // Drain any in-flight GCD menu callbacks before returning so Rust does not free `ctx` early.
            if (ctrl.inflightGroup != nil) {
                dispatch_group_wait(ctrl.inflightGroup, DISPATCH_TIME_FOREVER);
            }
            atomic_store(&g_stop_requested, 0);
        }
    }
}
