// Only a packaged editor loads its signed, private Sparkle framework.
// Keep the Blood executable usable without an @rpath dependency in tests.
#import <AppKit/AppKit.h>

@protocol SkinUpdater <NSObject>
@property(nonatomic) BOOL automaticallyChecksForUpdates;
@property(nonatomic, readonly) BOOL sessionInProgress;
- (BOOL)startUpdater:(NSError **)error;
- (void)checkForUpdatesInBackground;
@end

@protocol SkinController <NSObject>
@property(nonatomic, readonly) id<SkinUpdater> updater;
- (instancetype)initWithStartingUpdater:(BOOL)start updaterDelegate:(id)delegate userDriverDelegate:(id)driver;
- (void)checkForUpdates:(id)sender;
@end

@interface SkinUpdates : NSObject
@property(nonatomic, copy) NSString *feed;
@property(nonatomic, copy) void (^resume)(void);
@property(nonatomic) BOOL pending, skipped;
@end

@implementation SkinUpdates
- (NSString *)feedURLStringForUpdater:(id)updater { return self.feed; }

- (void)updater:(id)updater userDidMakeChoice:(NSInteger)choice forUpdate:(id)item state:(id)state {
    if (choice == 0) self.skipped = YES; // SPUUserUpdateChoiceSkip
}

// An AppKit callback can run inside SDL_WaitEvent. Never re-enter Blood or
// let the installer terminate the process while the editor is still saving.
- (BOOL)updater:(id)updater shouldPostponeRelaunchForUpdate:(id)item untilInvokingBlock:(void (^)(void))handler {
    self.resume = handler;
    self.pending = YES;
    return YES;
}

- (void)updater:(id)updater didAbortWithError:(NSError *)error {
    self.resume = nil;
    self.pending = NO;
}
@end

static SkinUpdates *delegate;
static id<SkinController> controller;

int32_t skin_sparkle_start(void) {
    @autoreleasepool {
        NSBundle *app = NSBundle.mainBundle;
        if (![app objectForInfoDictionaryKey:@"SUFeedURL"]) return 0;
        NSURL *url = [app.privateFrameworksURL URLByAppendingPathComponent:@"Sparkle.framework"];
        Class cls = [[NSBundle bundleWithURL:url] classNamed:@"SPUStandardUpdaterController"];
        delegate = [SkinUpdates new];
        controller = [[cls alloc] initWithStartingUpdater:NO updaterDelegate:delegate userDriverDelegate:nil];
        // The existing startup preference and channel resolver are the only
        // scheduler. Sparkle owns presentation, download, install and relaunch.
        controller.updater.automaticallyChecksForUpdates = NO;
        NSError *error = nil;
        if (![controller.updater startUpdater:&error]) {
            NSLog(@"Cannot start Sparkle: %@", error);
            controller = nil;
            return -1;
        }
        return 1;
    }
}

void skin_sparkle_check(const char *url, int32_t manual) {
    @autoreleasepool {
        if (delegate.resume) { delegate.pending = YES; return; }
        if (!controller.updater.sessionInProgress) delegate.feed = [NSString stringWithUTF8String:url];
        if (manual) [controller checkForUpdates:nil];
        else [controller.updater checkForUpdatesInBackground];
    }
}

int32_t skin_sparkle_poll(void) {
    if (delegate.skipped) { delegate.skipped = NO; return 1; }
    if (delegate.pending) return 2;
    return delegate.resume || controller.updater.sessionInProgress ? 3 : 0;
}

int32_t skin_sparkle_confirm(const char *title, const char *save, const char *later) {
    @autoreleasepool {
        NSAlert *alert = [NSAlert new];
        alert.messageText = [NSString stringWithUTF8String:title];
        [alert addButtonWithTitle:[NSString stringWithUTF8String:save]];
        [alert addButtonWithTitle:[NSString stringWithUTF8String:later]].keyEquivalent = @"\e";
        return [alert runModal] == NSAlertFirstButtonReturn;
    }
}

void skin_sparkle_finish(int32_t saved) {
    @autoreleasepool {
        delegate.pending = NO;
        if (!saved || !delegate.resume) return; // A later manual check retries.
        void (^install)(void) = delegate.resume;
        delegate.resume = nil;
        install();
    }
}
