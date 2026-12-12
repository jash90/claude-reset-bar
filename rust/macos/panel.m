#import <Cocoa/Cocoa.h>

typedef void (*Action)(int, const char *);
extern void billing_init(void (*report)(NSString *,int,NSNumber *,NSNumber *), const char *js, double interval);
extern void billing_register(NSString *key, BOOL claude, NSString *account);
extern void billing_remove(NSString *key);
extern void billing_poll(NSString *key);
extern void billing_refresh(void);
extern void billing_show(NSString *key, bool pl, bool manage);

static const CGFloat Width = 430;
static const CGFloat Header = 43;
static const CGFloat Footer = 40;
static Action sendAction;

@interface Surface : NSView
@property BOOL card;
@property CGFloat progress;
@property(strong) NSColor *tint;
@end

@implementation Surface
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)dirty {
    if (self.card) {
        NSBezierPath *path = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,.5,.5) xRadius:10 yRadius:10];
        [NSColor.controlBackgroundColor setFill]; [path fill];
        [NSColor.separatorColor setStroke]; [path stroke];
    } else if (self.tint) {
        [[NSColor.labelColor colorWithAlphaComponent:.10] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:3 yRadius:3] fill];
        if (self.progress > 0) {
            NSRect r = self.bounds;
            r.size.width = MAX(3,r.size.width * MIN(1,self.progress/100.));
            [self.tint setFill];
            [[NSBezierPath bezierPathWithRoundedRect:r xRadius:3 yRadius:3] fill];
        }
    }
}
@end

static NSTextField *text(NSView *parent, NSString *value, NSRect r, CGFloat size, CGFloat weight, NSColor *color) {
    NSTextField *v = [NSTextField labelWithString:value ?: @""];
    v.font = [NSFont systemFontOfSize:size weight:weight];
    v.lineBreakMode = NSLineBreakByTruncatingTail;
    v.maximumNumberOfLines = 1;
    v.textColor = color;
    v.frame = r;
    v.toolTip = value;
    [parent addSubview:v];
    return v;
}

static NSImage *symbol(NSString *name, CGFloat size) {
    NSImage *image = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
    return [image imageWithSymbolConfiguration:
            [NSImageSymbolConfiguration configurationWithPointSize:size weight:NSFontWeightMedium]];
}

static NSImageView *glyph(NSView *parent, NSString *name, NSRect frame, NSColor *color) {
    NSImageView *image = [NSImageView imageViewWithImage:symbol(name,frame.size.height-2)];
    image.contentTintColor = color;
    image.frame = frame;
    [parent addSubview:image];
    return image;
}

static void line(NSView *parent, CGFloat y) {
    NSBox *rule = [NSBox new];
    rule.boxType = NSBoxSeparator;
    rule.frame = NSMakeRect(16,y,Width-32,1);
    [parent addSubview:rule];
}

static NSColor *meterColor(double value, NSColor *accent) {
    if (value >= 95) return NSColor.systemRedColor;
    if (value >= 80) return NSColor.systemOrangeColor;
    return accent;
}

static Surface *account(NSDictionary *data, BOOL pl) {
    BOOL codex = [data[@"codex"] boolValue], error = [data[@"error"] boolValue];
    BOOL zai = [data[@"zai"] boolValue];
    BOOL vast = [data[@"kind"] isEqual:@"Vast"], router = [data[@"kind"] isEqual:@"OpenRouter"];
    NSColor *accent = vast ? NSColor.systemGreenColor : router ? NSColor.systemIndigoColor : zai ? NSColor.systemPurpleColor : codex ? NSColor.systemBlueColor : NSColor.systemOrangeColor;
    NSColor *secondary = NSColor.secondaryLabelColor;
    Surface *card = [[Surface alloc] initWithFrame:NSMakeRect(0,0,Width-28,100)];
    card.card = YES;
    NSString *icon = error ? @"exclamationmark.triangle.fill" : vast ? @"cpu" : router ? @"arrow.triangle.branch" : zai ? @"z.square.fill" : (codex ? @"chevron.left.forwardslash.chevron.right" : @"sun.max.fill");
    glyph(card,icon,NSMakeRect(10,6,19,18),error ? NSColor.systemRedColor : accent);
    NSArray *notes = data[@"notes"];
    BOOL wallet = (vast || router) && !error && notes.count;
    NSString *detail = data[@"detail"];
    NSString *title = data[@"title"];
    if (wallet && [title caseInsensitiveCompare:detail] != NSOrderedSame)
        title = [NSString stringWithFormat:@"%@ · %@",detail,title];
    NSTextField *right = text(card,wallet ? notes.firstObject : detail,NSZeroRect,
                              wallet ? 12 : 11,NSFontWeightMedium,wallet ? NSColor.labelColor : secondary);
    CGFloat width = MIN(177,ceil(right.intrinsicContentSize.width)+4);
    right.frame = NSMakeRect(390-width,7,width,17);
    right.alignment = NSTextAlignmentRight;
    if ([data[@"signedIn"] boolValue]) {
        NSImageView *check = glyph(card,@"checkmark.circle.fill",NSMakeRect(371-width,6,17,17),NSColor.systemGreenColor);
        check.toolTip = pl ? @"Zalogowano lokalnie" : @"Signed in locally";
        [check setAccessibilityLabel:check.toolTip];
        width += 20;
    }
    text(card,title,NSMakeRect(34,6,349-width,18),13,NSFontWeightSemibold,NSColor.labelColor);
    CGFloat y = 27;
    for (NSDictionary *row in data[@"bars"]) {
        BOOL idle = row[@"used"] == NSNull.null;
        CGFloat progress = idle ? 0 : [row[@"used"] doubleValue];
        NSColor *color = meterColor(progress,router ? accent : zai ? NSColor.systemPurpleColor : codex ? NSColor.systemBlueColor : NSColor.systemTealColor);
        NSString *reset = row[@"reset"];
        BOOL wide = [row[@"name"] length] > 6;
        CGFloat x = wide ? 130 : 62;
        CGFloat end = reset.length || idle ? 196 : 334;
        text(card,row[@"name"],NSMakeRect(11,y,x-15,17),12,NSFontWeightMedium,NSColor.labelColor);
        Surface *meter = [[Surface alloc] initWithFrame:NSMakeRect(x,y+6,end-x,5)];
        meter.tint = color;
        meter.progress = progress;
        [card addSubview:meter];
        NSTextField *percent = text(card,row[@"percent"],NSMakeRect(end+4,y,45,18),12,
             NSFontWeightSemibold,idle ? secondary : (progress >= 80 ? color : NSColor.labelColor));
        percent.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightSemibold];
        percent.alignment = NSTextAlignmentRight;
        if (reset.length || idle) {
            NSString *when = idle ? (pl ? @"brak aktywnego okna" : @"no active window") : reset;
            text(card,when,NSMakeRect(248,y+1,142,16),11,NSFontWeightRegular,secondary).alignment = NSTextAlignmentRight;
        }
        y += 18;
    }
    for (NSUInteger i = wallet ? 1 : 0; i < notes.count; i++) {
        NSString *note = notes[i];
        glyph(card,error ? @"info.circle" : @"creditcard",NSMakeRect(11,y+2,15,13),secondary);
        NSTextField *label = text(card,note,NSMakeRect(30,y,360,17),11,NSFontWeightRegular,
            error ? NSColor.systemRedColor : NSColor.labelColor);
        label.maximumNumberOfLines = 3;
        label.lineBreakMode = NSLineBreakByWordWrapping;
        CGFloat h = MIN(46,MAX(15,ceil([label.cell cellSizeForBounds:NSMakeRect(0,0,360,1000)].height)));
        label.frame = NSMakeRect(30,y,360,h);
        y += h+2;
    }
    [card setFrameSize:NSMakeSize(Width-28,y+5)];
    return card;
}

@interface BalanceTile : NSObject
@property(strong) NSTextField *balance, *promotion;
@property(copy) NSString *key, *account;
@property BOOL claude;
@property(strong) NSNumber *cents, *promo;
@property int status;
- (CGFloat)height;
- (void)update:(BOOL)pl;
@end

@implementation BalanceTile
- (CGFloat)height { return self.promo ? 49 : 30; }
- (void)update:(BOOL)pl {
    NSString *s = pl ? @"Połącz konto  ›" : @"Connect  ›";
    if (self.cents || self.promo) {
        NSNumberFormatter *usd = [NSNumberFormatter new];
        usd.locale = [NSLocale localeWithLocaleIdentifier:pl ? @"pl_PL" : @"en_US"];
        usd.numberStyle = NSNumberFormatterDecimalStyle;
        usd.minimumFractionDigits = usd.maximumFractionDigits = 2;
        s = self.cents ? [NSString stringWithFormat:pl ? @"Saldo %@ USD" : @"Balance %@ USD",
            [usd stringFromNumber:@(self.cents.doubleValue/100.)]] : @"—";
        if (self.promo) self.promotion.stringValue = [NSString stringWithFormat:@"%@ USD",
            [usd stringFromNumber:@(self.promo.doubleValue/100.)]];
    } else if (self.status == 2) s = pl ? @"Brak odczytu  ›" : @"Unavailable  ›";
    else if (self.status == 3) s = pl ? @"Zaloguj ponownie  ›" : @"Sign in again  ›";
    else if (self.status == 4) s = pl ? @"Odświeżanie…" : @"Refreshing…";
    self.balance.stringValue = s;
    self.balance.toolTip = s;
}
@end

@interface Panel : NSObject <NSPopoverDelegate>
@property(strong) NSStatusItem *item;
@property(strong) NSPopover *popover;
@property(strong) NSDictionary *model;
@property(strong) NSScrollView *scroll;
@property(strong) NSMutableDictionary<NSString *, BalanceTile *> *tiles;
@property BOOL refreshing;
- (void)draw;
@end
static Panel *panel;

static void reportBalance(NSString *key, int status, NSNumber *cents, NSNumber *promo) {
    BalanceTile *tile = panel.tiles[key];
    CGFloat oldHeight = tile.height;
    BOOL wasOff = !tile.status;
    tile.status = status;
    if (status != 4) {
        tile.cents = cents;
        tile.promo = promo;
        if (panel.popover.shown && (oldHeight != tile.height || wasOff != !status)) [panel draw];
    }
    [tile update:[panel.model[@"pl"] boolValue]];
}

@implementation Panel
- (BOOL)pl { return [self.model[@"pl"] boolValue]; }
- (void)toggle:(id)sender {
    if (self.popover.shown) { [self.popover performClose:nil]; return; }
    [self draw];
    [NSApp activateIgnoringOtherApps:YES];
    [self.popover showRelativeToRect:self.item.button.bounds ofView:self.item.button preferredEdge:NSRectEdgeMinY];
}
- (NSButton *)button:(NSView *)parent name:(NSString *)name title:(NSString *)title frame:(NSRect)frame tag:(NSInteger)tag {
    NSButton *button = [NSButton buttonWithTitle:title image:symbol(name,15) target:self action:@selector(clicked:)];
    button.bordered = NO;
    button.tag = tag;
    button.imagePosition = title.length ? NSImageLeading : NSImageOnly;
    button.frame = frame;
    button.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    button.contentTintColor = NSColor.labelColor;
    [parent addSubview:button];
    return button;
}
- (void)syncBilling {
    NSMutableSet *unused = [NSMutableSet setWithArray:self.tiles.allKeys];
    NSArray *links = self.model[@"billing"] ?: @[];
    for (NSDictionary *link in [links arrayByAddingObjectsFromArray:@[@{@"id":@"OpenAI"},@{@"id":@"Claude"}]]) {
        NSString *key = link[@"id"];
        BOOL linked = link[@"kind"] != nil;
        if (!linked && [links filteredArrayUsingPredicate:[NSPredicate predicateWithFormat:@"id == %@",key]].count) continue;
        [unused removeObject:key];
        BalanceTile *tile = self.tiles[key] ?: [BalanceTile new];
        tile.claude = linked ? ![link[@"kind"] isEqual:@"Codex"] : [key isEqual:@"Claude"];
        tile.key = key;
        tile.account = link[@"name"];
        self.tiles[key] = tile;
        billing_register(key,tile.claude,tile.account);
    }
    for (NSString *key in unused) {
        [self.tiles removeObjectForKey:key];
        billing_remove(key);
    }
}
- (void)addBalance:(BalanceTile *)tile to:(Surface *)card top:(CGFloat)top {
    NSString *provider = tile.claude ? @"Claude API" : @"OpenAI API";
    glyph(card,tile.claude ? @"sun.max.fill" : @"wallet.pass",NSMakeRect(10,top+6,19,18),
          tile.claude ? NSColor.systemOrangeColor : NSColor.systemTealColor);
    text(card,provider,NSMakeRect(34,top+6,115,18),12,NSFontWeightSemibold,NSColor.labelColor);
    tile.balance = text(card,@"",NSMakeRect(150,top+6,240,17),12,NSFontWeightMedium,NSColor.labelColor);
    tile.balance.alignment = NSTextAlignmentRight;
    tile.promotion = nil;
    if (tile.promo) {
        glyph(card,@"gift",NSMakeRect(10,top+25,19,16),NSColor.systemOrangeColor);
        text(card,self.pl ? @"Promocyjne" : @"Promotional",NSMakeRect(34,top+25,115,17),12,NSFontWeightMedium,NSColor.labelColor);
        tile.promotion = text(card,@"",NSMakeRect(150,top+25,240,17),12,NSFontWeightMedium,NSColor.labelColor);
        tile.promotion.alignment = NSTextAlignmentRight;
    }
    [tile update:self.pl];
    NSButton *open = [self button:card name:@"wallet.pass" title:@"" frame:NSMakeRect(8,top,Width-44,tile.height-1) tag:7];
    open.image = nil;
    open.identifier = tile.key;
    open.toolTip = [NSString stringWithFormat:self.pl ? @"Saldo organizacji %@" : @"%@ organization balance",provider];
    [open setAccessibilityLabel:open.toolTip];
}
- (void)draw {
    BOOL pl = self.pl;
    CGFloat offset = self.scroll.contentView.bounds.origin.y;
    Surface *list = [[Surface alloc] initWithFrame:NSMakeRect(0,0,Width,1)];
    CGFloat y = 1;
    for (NSDictionary *row in self.model[@"cards"]) {
        Surface *card = account(row,pl);
        for (NSString *key in row[@"billing"]) {
            if (!self.tiles[key]) continue;
            CGFloat top = card.frame.size.height - 4;
            [card setFrameSize:NSMakeSize(Width-28,top+self.tiles[key].height)];
            line(card,top);
            [self addBalance:self.tiles[key] to:card top:top];
        }
        [card setFrameOrigin:NSMakePoint(14,y)];
        [list addSubview:card];
        y += card.frame.size.height + 5;
    }
    if (y == 1) {
        text(list,self.model[@"empty"],NSMakeRect(18,18,Width-36,26),13,NSFontWeightRegular,NSColor.secondaryLabelColor);
        y = 60;
    }
    for (NSString *key in @[@"OpenAI",@"Claude"]) {
        BalanceTile *tile = self.tiles[key];
        if (!tile || tile.account.length) continue;
        if (!tile.status && [self.model[@"billing"] count]) continue;
        Surface *api = [[Surface alloc] initWithFrame:NSMakeRect(14,y,Width-28,tile.height+2)];
        api.card = YES;
        [self addBalance:tile to:api top:0];
        [list addSubview:api];
        y += api.frame.size.height + 5;
    }
    [list setFrameSize:NSMakeSize(Width,y)];
    NSScreen *screen = self.item.button.window.screen ?: NSScreen.mainScreen;
    CGFloat visible = MIN(y,MAX(160,screen.visibleFrame.size.height-Header-Footer-46));
    CGFloat height = Header+visible+Footer;
    Surface *root = [[Surface alloc] initWithFrame:NSMakeRect(0,0,Width,height)];
    text(root,pl ? @"Limity użycia" : @"Usage limits",NSMakeRect(18,10,230,23),16,NSFontWeightBold,NSColor.labelColor);
    NSButton *reload = [self button:root name:@"arrow.clockwise" title:@"" frame:NSMakeRect(340,5,34,32) tag:0];
    reload.toolTip = self.model[@"refresh"];
    reload.enabled = !self.refreshing;
    [reload setAccessibilityLabel:reload.toolTip];
    NSButton *more = [self button:root name:@"ellipsis.circle" title:@"" frame:NSMakeRect(380,5,34,32) tag:6];
    more.toolTip = pl ? @"Ustawienia" : @"Settings";
    [more setAccessibilityLabel:more.toolTip];
    self.scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,Header,Width,visible)];
    self.scroll.drawsBackground = NO;
    self.scroll.hasVerticalScroller = YES;
    self.scroll.scrollerStyle = NSScrollerStyleOverlay;
    self.scroll.documentView = list;
    [root addSubview:self.scroll];
    [self.scroll.contentView scrollToPoint:NSMakePoint(0,MIN(offset,y-visible))];
    [self.scroll reflectScrolledClipView:self.scroll.contentView];
    CGFloat bottom = Header+visible;
    line(root,bottom);
    [self button:root name:@"person.2" title:self.model[@"manage"] frame:NSMakeRect(12,bottom+5,182,30) tag:1];
    [self button:root name:@"plus.circle" title:self.model[@"add"] frame:NSMakeRect(256,bottom+5,160,30) tag:2];
    self.popover.contentViewController.view = root;
    self.popover.contentSize = root.frame.size;
}
- (NSMenuItem *)entry:(NSString *)title tag:(NSInteger)tag {
    NSMenuItem *item = [[NSMenuItem alloc] initWithTitle:title action:@selector(clicked:) keyEquivalent:@""];
    item.tag = tag;
    item.target = self;
    return item;
}
- (void)settings:(NSButton *)sender {
    NSMenu *settings = [NSMenu new];
    NSMenu *choices = [NSMenu new];
    for (NSDictionary *opt in self.model[@"choices"]) {
        NSMenuItem *item = [self entry:opt[@"title"] tag:5];
        item.state = [opt[@"checked"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
        item.representedObject = [NSJSONSerialization dataWithJSONObject:opt[@"choice"] options:NSJSONWritingFragmentsAllowed error:nil];
        [choices addItem:item];
    }
    [settings addItemWithTitle:self.model[@"menu"] action:nil keyEquivalent:@""].submenu = choices;
    NSMenu *langs = [NSMenu new];
    NSInteger i = 0;
    for (NSString *lang in self.model[@"languages"]) {
        NSMenuItem *item = [self entry:lang tag:10+i];
        if (i++ == [self.model[@"languageIndex"] integerValue]) item.state = NSControlStateValueOn;
        [langs addItem:item];
    }
    [settings addItemWithTitle:self.model[@"language"] action:nil keyEquivalent:@""].submenu = langs;
    NSMenu *billing = [NSMenu new];
    for (NSString *key in [self.tiles.allKeys sortedArrayUsingSelector:@selector(compare:)]) {
        BalanceTile *tile = self.tiles[key];
        NSString *title = tile.claude ? @"Claude API" : @"OpenAI API";
        if (tile.account.length) title = [NSString stringWithFormat:@"%@ · %@",title,tile.account];
        else title = [NSString stringWithFormat:self.pl ? @"%@ · główna sesja" : @"%@ · main session",title];
        NSMenuItem *entry = [self entry:title tag:8];
        entry.representedObject = key;
        [billing addItem:entry];
    }
    [settings addItemWithTitle:self.pl ? @"Rozliczenia API" : @"API billing" action:nil keyEquivalent:@""].submenu = billing;
    [settings addItem:[self entry:self.model[@"config"] tag:3]];
    [settings addItem:NSMenuItem.separatorItem];
    [settings addItem:[self entry:self.model[@"quit"] tag:4]];
    [settings popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,NSMaxY(sender.bounds)) inView:sender];
}
- (void)clicked:(id)sender {
    NSInteger tag = [sender tag];
    if (tag == 6) { [self settings:sender]; return; }
    if (tag == 7 || tag == 8) {
        NSString *key = tag == 7 ? [sender identifier] : [sender representedObject];
        BalanceTile *tile = self.tiles[key];
        if (!tile) return;
        if (tag == 7 && (tile.status == 1 || tile.status == 4)) {
            billing_poll(key);
            return;
        }
        [self.popover performClose:nil];
        billing_show(key, self.pl, tag == 8);
        return;
    }
    if (tag == 0) {
        self.refreshing = YES;
        [sender setEnabled:NO];
        [self draw];
        billing_refresh();
    } else if (tag < 5) [self.popover performClose:nil];
    NSString *arg = tag == 5 ? [[NSString alloc] initWithData:[sender representedObject] encoding:NSUTF8StringEncoding] : nil;
    sendAction((int)tag,arg.UTF8String);
    if (tag == 4) [NSApp terminate:nil];
}
@end

void panel_connect(const char *identifier) {
    NSString *key = [NSString stringWithUTF8String:identifier];
    dispatch_async(dispatch_get_main_queue(), ^{
        if (panel.tiles[key] && panel.tiles[key].status == 0) billing_show(key,panel.pl,false);
    });
}

void panel_update(const uint8_t *data, size_t count, const uint8_t *icon, size_t length) {
    @autoreleasepool {
        NSData *bytes = [NSData dataWithBytes:data length:count];
        NSData *png = [NSData dataWithBytes:icon length:length];
        dispatch_async(dispatch_get_main_queue(), ^{
            NSDictionary *model = [NSJSONSerialization JSONObjectWithData:bytes options:0 error:NULL];
            if (!model || !panel) return;
            panel.model = model;
            [panel syncBilling];
            panel.refreshing = NO;
            NSImage *image = [[NSImage alloc] initWithData:png];
            image.size = NSMakeSize(17,17);
            image.template = YES;
            panel.item.button.image = image;
            panel.item.button.imagePosition = NSImageLeading;
            panel.item.button.title = [@" " stringByAppendingString:model[@"title"]];
            if (panel.popover.shown) [panel draw];
        });
    }
}
void panel_run(Action callback, const char *js, double seconds) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        sendAction = callback;
        panel = [Panel new];
        panel.popover = [NSPopover new];
        panel.popover.behavior = NSPopoverBehaviorTransient;
        panel.popover.contentViewController = [NSViewController new];
        panel.item = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
        panel.item.button.target = panel;
        panel.item.button.action = @selector(toggle:);
        panel.tiles = [NSMutableDictionary new];
        billing_init(reportBalance,js,seconds);
        [NSApp run];
    }
}
