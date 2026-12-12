// Each provider has its own WebKit reader. Only USD cents and status reach the panel.
#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>

typedef void (*Report)(NSString *, int, NSNumber *, NSNumber *);
enum { Off, Current, Unavailable, Login, Loading };

static BOOL isOverview(NSURL *url, BOOL claude) {
    if (![url.scheme isEqual:@"https"] || (url.port && url.port.integerValue != 443)) return NO;
    if (claude) return [url.host isEqual:@"platform.claude.com"] &&
        [@[@"/settings/billing", @"/billing", @"/settings/organization/billing", @"/spending/billing"] containsObject:url.path];
    return [url.host isEqual:@"platform.openai.com"] &&
        [@[@"/settings/organization/billing/overview", @"/settings/organization/billing",
           @"/account/billing/overview", @"/account/billing"] containsObject:url.path];
}

@interface Billing : NSObject <NSWindowDelegate, WKNavigationDelegate>
@property(nonatomic,strong) NSWindow *window, *renderWindow;
@property(nonatomic,strong) WKWebView *web;
@property(nonatomic,strong) NSTextField *status;
@property(nonatomic,copy) NSString *script, *key, *account;
@property(nonatomic,strong) WKWebsiteDataStore *session;
@property(nonatomic) Report report;
@property(nonatomic) BOOL claude, pl, clearing, evaluating, manage;
@property(nonatomic) NSUInteger generation;
@property(nonatomic,strong) NSDate *started;
@property(nonatomic,strong) NSTimer *timer;
@end

@implementation Billing
- (NSString *)enabledKey { return [self.key stringByAppendingString:@"BillingConnected"]; }
- (NSString *)caption {
    return self.account.length ? [NSString stringWithFormat:@"%@ · %@",self.provider,self.account] : self.provider;
}
- (NSString *)provider { return self.claude ? @"Claude API" : @"OpenAI API"; }
- (NSString *)overview {
    return self.claude ? @"https://platform.claude.com/spending/billing" :
        @"https://platform.openai.com/settings/organization/billing/overview";
}
- (WKWebsiteDataStore *)store {
    if ([self.key isEqual:@"OpenAI"]) return WKWebsiteDataStore.defaultDataStore;
    if (self.session) return self.session;
    NSString *uuid = [self.key isEqual:@"Claude"] ? @"26F01C15-7351-4151-8876-23CCD14F6071" : self.key;
    NSUUID *identifier = [[NSUUID alloc] initWithUUIDString:uuid];
    if (identifier && [WKWebsiteDataStore respondsToSelector:@selector(dataStoreForIdentifier:)]) {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"
        self.session = [WKWebsiteDataStore dataStoreForIdentifier:identifier];
#pragma clang diagnostic pop
    } else self.session = WKWebsiteDataStore.nonPersistentDataStore;
    return self.session;
}
- (void)prepare {
    if (self.web) return;
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    config.websiteDataStore = self.store;
    self.web = [[WKWebView alloc] initWithFrame:NSMakeRect(0,0,980,680) configuration:config];
    self.web.navigationDelegate = self;
    self.web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
}
// Claude postpones fetching balances while WebKit reports a hidden document.
// Keep a transparent, click-through rendering surface only during background reads.
- (void)prepareRendering {
    if (!self.claude || self.window || self.renderWindow) return;
    NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,40,40)
        styleMask:NSWindowStyleMaskBorderless backing:NSBackingStoreBuffered defer:NO];
    self.renderWindow = w;
    w.opaque = NO;
    w.backgroundColor = NSColor.clearColor;
    w.hasShadow = NO;
    w.ignoresMouseEvents = YES;
    w.level = NSFloatingWindowLevel;
    w.excludedFromWindowsMenu = YES;
    [w center];
    self.web.alphaValue = 0;
    [w.contentView addSubview:self.web];
    [w orderFrontRegardless];
}
- (void)conceal:(BOOL)concealed {
    if (self.claude) self.web.alphaValue = (concealed || self.renderWindow) ? 0 : 1;
    else self.web.hidden = concealed;
}
- (void)stop {
    self.generation++;
    self.evaluating = NO;
    [self.timer invalidate];
    self.timer = nil;
    [self.web stopLoading];
    self.web.navigationDelegate = nil;
    [self.web removeFromSuperview];
    [self.renderWindow orderOut:nil];
    self.renderWindow = nil;
    self.web = nil;
}
- (void)windowWillClose:(NSNotification *)note {
    [self stop];
    self.window = nil;
    self.status = nil;
}
- (void)disconnect {
    if (self.clearing) return;
    self.clearing = YES;
    [[NSUserDefaults standardUserDefaults] removeObjectForKey:self.enabledKey];
    [self.window close];
    [self stop];
    self.report(self.key, Off, nil, nil);
    // This application uses its private WebKit store exclusively for billing.
    WKWebsiteDataStore *store = self.store;
    [store removeDataOfTypes:WKWebsiteDataStore.allWebsiteDataTypes modifiedSince:NSDate.distantPast
          completionHandler:^{ self.clearing = NO; }];
}
- (void)load {
    if (self.clearing) return;
    [self prepare];
    self.generation++;
    self.evaluating = NO;
    self.started = NSDate.date;
    [self prepareRendering];
    [self conceal:!self.manage];
    [self.timer invalidate];
    self.status.stringValue = self.pl ? @"Pobieranie salda…" : @"Reading balance…";
    self.timer = [NSTimer scheduledTimerWithTimeInterval:1 target:self selector:@selector(inspect:) userInfo:nil repeats:YES];
    [self.web loadRequest:[NSURLRequest requestWithURL:[NSURL URLWithString:self.overview]
        cachePolicy:NSURLRequestReloadIgnoringLocalCacheData timeoutInterval:25]];
}
- (void)inspect:(NSTimer *)timer {
    if (timer != self.timer) return;
    BOOL visible = self.window != nil;
    if (!visible && -self.started.timeIntervalSinceNow > 35) {
        self.report(self.key, Unavailable, nil, nil);
        [self stop];
        return;
    }
    if (self.evaluating || self.web.loading) return;
    if (!isOverview(self.web.URL,self.claude)) {
        if (!self.web.URL) return;
        [self conceal:NO];
        self.status.stringValue = self.pl ? @"Po zalogowaniu kliknij „Saldo”." : @"After signing in, click Balance.";
        if (!visible) {
            self.report(self.key, Login, nil, nil);
            [self stop];
        }
        return;
    }
    // A redirect or a single-page navigation can return to billing after sign-in.
    // Keep the overview out of the sign-in flow while checking the balance.
    if (!self.manage && -self.started.timeIntervalSinceNow < 8) [self conceal:YES];
    NSUInteger request = self.generation;
    self.evaluating = YES;
    [self.web evaluateJavaScript:self.script inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld
        completionHandler:^(id value, NSError *error) {
            if (request != self.generation) return;
            self.evaluating = NO;
            if (!isOverview(self.web.URL,self.claude)) return;
            BOOL grouped = [value isKindOfClass:NSDictionary.class];
            NSNumber *balance = grouped ? value[@"balance"] : value;
            NSNumber *promo = grouped ? value[@"promo"] : nil;
            if (![balance isKindOfClass:NSNumber.class]) balance = nil;
            if (![promo isKindOfClass:NSNumber.class]) promo = nil;
            if (error || (!balance && !promo)) {
                if (-self.started.timeIntervalSinceNow > 8) {
                    [self conceal:NO];
                    self.status.stringValue = self.pl ? @"Brak widocznego salda w USD." : @"No visible USD credit balance.";
                }
                return;
            }
            // The promotional summary may render after the purchased balance.
            if (self.claude && !promo && -self.started.timeIntervalSinceNow < 4) return;
            [[NSUserDefaults standardUserDefaults] setBool:YES forKey:self.enabledKey];
            self.report(self.key, Current, balance, promo);
            if (!self.window) {
                [self stop];
                return;
            }
            if (!self.manage) {
                // windowWillClose stops the reader, preserving the WebKit login.
                [self.window close];
                return;
            }
            NSNumberFormatter *fmt = [NSNumberFormatter new];
            fmt.locale = [NSLocale localeWithLocaleIdentifier:self.pl ? @"pl_PL" : @"en_US"];
            fmt.numberStyle = NSNumberFormatterDecimalStyle;
            fmt.minimumFractionDigits = fmt.maximumFractionDigits = 2;
            NSMutableArray *amounts = [NSMutableArray new];
            if (balance) [amounts addObject:[NSString stringWithFormat:self.pl ? @"Saldo %@ USD" : @"Balance %@ USD",
                [fmt stringFromNumber:@(balance.doubleValue / 100.)]]];
            if (promo) [amounts addObject:[NSString stringWithFormat:self.pl ? @"Promocyjne %@ USD" : @"Promotional %@ USD",
                [fmt stringFromNumber:@(promo.doubleValue / 100.)]]];
            self.status.stringValue = [amounts componentsJoinedByString:@" · "];
            [self.timer invalidate];
            self.timer = nil;
        }];
}
- (void)webView:(WKWebView *)web didStartProvisionalNavigation:(WKNavigation *)nav {
    self.generation++;
    self.evaluating = NO;
    if (!self.timer) self.timer = [NSTimer scheduledTimerWithTimeInterval:1 target:self selector:@selector(inspect:) userInfo:nil repeats:YES];
}
- (void)webView:(WKWebView *)web didCommitNavigation:(WKNavigation *)nav {
    self.started = NSDate.date;
    [self conceal:!self.manage && isOverview(web.URL,self.claude)];
    self.window.title = [NSString stringWithFormat:@"%@ — %@",self.caption,web.URL.host ?: @""];
}
- (void)webView:(WKWebView *)web decidePolicyForNavigationAction:(WKNavigationAction *)action
     decisionHandler:(void (^)(WKNavigationActionPolicy))reply {
    NSURL *url = action.request.URL;
    if (!action.targetFrame) { reply(WKNavigationActionPolicyCancel); return; }
    if (!action.targetFrame.mainFrame) { reply(WKNavigationActionPolicyAllow); return; }
    BOOL providerHost = self.claude ?
        ([url.host isEqual:@"claude.com"] || [url.host hasSuffix:@".claude.com"] ||
         [url.host isEqual:@"claude.ai"] || [url.host hasSuffix:@".claude.ai"] ||
         [url.host isEqual:@"anthropic.com"] || [url.host hasSuffix:@".anthropic.com"]) :
        ([url.host hasSuffix:@".openai.com"] || [url.host isEqual:@"openai.com"] ||
         [url.host isEqual:@"chatgpt.com"] || [url.host hasSuffix:@".chatgpt.com"]);
    BOOL trusted = [url.scheme isEqual:@"https"] && (!url.port || url.port.integerValue == 443)
        && (providerHost || [@[@"accounts.google.com", @"appleid.apple.com", @"account.apple.com",
               @"login.microsoftonline.com", @"login.live.com"] containsObject:url.host]);
    if (!trusted) self.status.stringValue = self.pl ? @"Zablokowano zewnętrzną stronę." : @"External navigation blocked.";
    reply(trusted ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (void)show {
    if (self.clearing) return;
    if (!self.window) {
        if (self.renderWindow) [self stop];
        [self prepare];
        NSWindow *w = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,980,730)
            styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable|NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        self.window = w;
        w.releasedWhenClosed = NO;
        w.delegate = self;
        w.title = self.caption;
        w.contentMinSize = NSMakeSize(740,480);
        [w center];
        self.web.frame = NSMakeRect(0,0,980,680);
        [w.contentView addSubview:self.web];
        self.status = [NSTextField labelWithString:@""];
        self.status.frame = NSMakeRect(18,694,440,22);
        self.status.autoresizingMask = NSViewMinYMargin;
        [w.contentView addSubview:self.status];
        NSArray *titles = self.pl ? @[@"Saldo", @"Odłącz i wyczyść sesję"] : @[@"Balance", @"Disconnect and clear session"];
        for (int i=0; i<2; i++) {
            NSButton *button = [NSButton buttonWithTitle:titles[i] target:self action:i ? @selector(disconnect) : @selector(load)];
            button.frame = NSMakeRect(i ? 718 : 592,688,i ? 250 : 120,32);
            button.autoresizingMask = NSViewMinYMargin | NSViewMinXMargin;
            [w.contentView addSubview:button];
        }
        [self load];
    }
    [NSApp activateIgnoringOtherApps:YES];
    [self.window makeKeyAndOrderFront:nil];
}
@end

static NSMutableDictionary<NSString *,Billing *> *readers;
static Report notifyPanel;
static NSString *balanceScript;

void billing_poll(NSString *key) {
    Billing *controller = readers[key];
    if (!controller || controller.web || controller.clearing ||
        ![NSUserDefaults.standardUserDefaults boolForKey:controller.enabledKey]) return;
    controller.report(key, Loading, nil, nil);
    controller.manage = NO;
    [controller load];
}
void billing_register(NSString *key, BOOL claude, NSString *account) {
    Billing *controller = readers[key];
    if (!controller) {
        controller = [Billing new];
        controller.key = key;
        controller.claude = claude;
        controller.report = notifyPanel;
        controller.script = balanceScript;
        readers[key] = controller;
        billing_poll(key);
    }
    controller.account = account;
}
void billing_remove(NSString *key) {
    Billing *controller = readers[key];
    [readers removeObjectForKey:key];
    [controller.window close];
    [controller stop];
}
void billing_clear(const char *identifier) {
    NSString *key = [NSString stringWithUTF8String:identifier];
    dispatch_async(dispatch_get_main_queue(), ^{
        Billing *controller = readers[key];
        if (!controller) return;
        [readers removeObjectForKey:key];
        [controller disconnect];
    });
}
void billing_refresh(void) {
    for (NSString *key in readers.allKeys) billing_poll(key);
}
void billing_init(Report report, const char *js, double interval) {
    readers = [NSMutableDictionary new];
    notifyPanel = report;
    balanceScript = [NSString stringWithUTF8String:js];
    [NSTimer scheduledTimerWithTimeInterval:interval repeats:YES block:^(NSTimer *timer){ billing_refresh(); }];
}
void billing_show(NSString *key, bool pl, bool manage) {
    Billing *controller = readers[key];
    controller.manage = manage;
    if (manage) [controller conceal:NO];
    controller.pl = pl;
    [controller show];
}

// One-shot check of the main Claude Console profile, without opening a window.
static int checkStatus;
static void finishCheck(void) {
    [NSApp stop:nil];
    [NSApp postEvent:[NSEvent otherEventWithType:NSEventTypeApplicationDefined location:NSZeroPoint
        modifierFlags:0 timestamp:0 windowNumber:0 context:nil subtype:0 data1:0 data2:0] atStart:NO];
}
static void checkResult(NSString *key, int status, NSNumber *balance, NSNumber *promo) {
    checkStatus = status;
    finishCheck();
    if (status == Current) {
        printf("Claude API USD cents: balance=%s promotional=%s\n",
               balance.stringValue.UTF8String ?: "unknown", promo.stringValue.UTF8String ?: "unknown");
    }
}
int billing_check(const char *js) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        [NSApp finishLaunching];
        Billing *reader = [Billing new];
        reader.claude = YES;
        reader.key = @"Claude";
        reader.script = [NSString stringWithUTF8String:js];
        reader.report = checkResult;
        checkStatus = Loading;
        [reader load];
        [NSTimer scheduledTimerWithTimeInterval:40 repeats:NO block:^(NSTimer *timer){ finishCheck(); }];
        [NSApp run];
        [reader stop];
        if (checkStatus == Current) return 0;
        fprintf(stderr, "%s\n", checkStatus == Login ? "Billing page not reached" : "No visible USD balance");
        return 1;
    }
}
