// Native --accounts child. Only the parent checks credentials and edits the config.
// Messages follow ToWindow and EditRequest, one JSON object per line.
#import <Cocoa/Cocoa.h>

@interface AccountSurface : NSView
@property BOOL group;
@property(strong) NSColor *color;
@property CGFloat value;
@end
@implementation AccountSurface
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)dirty {
    if (self.group) {
        NSBezierPath *path = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,.5,.5) xRadius:14 yRadius:14];
        [NSColor.controlBackgroundColor setFill]; [path fill];
        [NSColor.separatorColor setStroke]; [path stroke];
    } else if (self.color) {
        NSRect r = self.bounds;
        BOOL badge = r.size.height > 10;
        CGFloat radius = badge ? 11 : 3;
        [[(badge ? self.color : NSColor.labelColor) colorWithAlphaComponent:.12] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:r xRadius:radius yRadius:radius] fill];
        if (!badge && self.value > 0) {
            r.size.width = MAX(3, r.size.width * MIN(1, self.value / 100));
            [self.color setFill];
            [[NSBezierPath bezierPathWithRoundedRect:r xRadius:3 yRadius:3] fill];
        }
    }
}
@end

static NSTextField *label(NSView *parent, NSString *title, NSRect r, CGFloat size, CGFloat weight, NSColor *color) {
    NSTextField *field = [NSTextField labelWithString:title ?: @""];
    field.frame = r;
    field.font = [NSFont systemFontOfSize:size weight:weight];
    field.textColor = color;
    field.lineBreakMode = NSLineBreakByTruncatingMiddle;
    field.toolTip = title;
    [parent addSubview:field];
    return field;
}

static NSImage *symbol(NSString *name, CGFloat points) {
    return [[NSImage imageWithSystemSymbolName:name accessibilityDescription:nil]
        imageWithSymbolConfiguration:[NSImageSymbolConfiguration configurationWithPointSize:points weight:NSFontWeightMedium]];
}

static NSButton *button(NSView *parent, NSString *title, NSRect frame, id target, SEL action) {
    NSButton *b = [NSButton buttonWithTitle:title target:target action:action];
    b.frame = frame;
    [parent addSubview:b];
    return b;
}

static BOOL automatic(NSDictionary *row) {
    return [row[@"kind"] isEqual:@"ClaudeCode"] || [row[@"kind"] isEqual:@"Codex"];
}

@interface Accounts : NSObject <NSWindowDelegate>
@property(strong) NSWindow *window, *sheet;
@property(strong) NSScrollView *list;
@property(strong) NSTextField *message, *nameField, *pathField, *hint, *inputTitle, *feedback;
@property(strong) NSSecureTextField *secret;
@property(strong) NSSegmentedControl *service;
@property(strong) NSButton *save, *cancel, *browse;
@property(strong) NSPopUpButton *organizations;
@property(strong) NSArray *rows, *billing;
@property(strong) NSDictionary *editing;
@property(copy) NSString *operation;
@property BOOL pl, busy;
@end

#define T(pol,eng) (self.pl ? @pol : @eng)

@implementation Accounts
- (void)start {
    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,824,600)
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable|NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    self.window.releasedWhenClosed = NO;
    self.window.contentMinSize = NSMakeSize(730,400);
    self.window.title = @"Claude Reset Bar";
    [self.window center];
    self.window.delegate = self;
}
- (void)windowWillClose:(NSNotification *)note { [NSApp terminate:nil]; }
- (void)windowDidResize:(NSNotification *)note { [self render]; }

- (void)send:(NSDictionary *)request {
    if (self.busy) return;
    NSData *data = [NSJSONSerialization dataWithJSONObject:request options:0 error:NULL];
    if (!data) {
        [self saveFailed];
        return;
    }
    self.busy = YES;
    NSString *progress = T("Zapisywanie…","Saving…");
    if (self.sheet) {
        self.save.enabled = self.cancel.enabled = NO;
        self.feedback.textColor = NSColor.secondaryLabelColor;
        self.feedback.stringValue = progress;
        for (NSView *v in self.sheet.contentView.subviews)
            if ([v isKindOfClass:NSControl.class] && ![v isKindOfClass:NSTextField.class]) [(NSControl *)v setEnabled:NO];
        self.nameField.editable = self.secret.editable = self.pathField.editable = NO;
    } else self.message.stringValue = progress;
    if (fwrite(data.bytes,1,data.length,stdout) != data.length ||
        fputc('\n',stdout) == EOF || fflush(stdout) == EOF) [self saveFailed];
}

- (void)saveFailed {
    [self receive:@{@"msg":@"result", @"result":@{@"error":@YES, @"organizations":@[],
        @"text":T("Nie udało się wysłać zmian. Otwórz ponownie okno kont.",
                  "Could not send changes. Reopen the accounts window.")}}];
}

- (void)meters:(NSDictionary *)row inView:(NSView *)view x:(CGFloat)x y:(CGFloat)y {
    NSArray *meters = row[@"meters"];
    NSColor *secondary = NSColor.secondaryLabelColor;
    if (!meters.count) {
        NSTextField *f = label(view,row[@"status"],NSMakeRect(x,y+18,172,40),12,NSFontWeightRegular,secondary);
        f.lineBreakMode = NSLineBreakByWordWrapping;
        f.maximumNumberOfLines = 2;
        if ([f.cell cellSizeForBounds:NSMakeRect(0,0,172,1000)].height < 20) f.frame = NSMakeRect(x,y+28,172,19);
        return;
    }
    CGFloat baseline = y + (meters.count == 1 ? 28 : 17);
    for (NSArray *pair in meters) {
        BOOL idle = pair[1] == NSNull.null;
        CGFloat n = idle ? 0 : [pair[1] doubleValue];
        NSColor *tint = n >= 95 ? NSColor.systemRedColor : n >= 80 ? NSColor.systemOrangeColor :
            [row[@"kind"] isEqual:@"Codex"] ? NSColor.systemBlueColor : NSColor.systemTealColor;
        label(view,pair[0],NSMakeRect(x,baseline,37,18),12,NSFontWeightMedium,secondary);
        AccountSurface *bar = [[AccountSurface alloc] initWithFrame:NSMakeRect(x+39,baseline+5,84,6)];
        bar.color = tint;
        bar.value = n;
        [view addSubview:bar];
        NSString *percent = idle ? @"—" : [NSString stringWithFormat:@"%.0f%%",n];
        NSTextField *value = label(view,percent,NSMakeRect(x+125,baseline,47,18),12,NSFontWeightSemibold,
            idle ? secondary : n >= 80 ? tint : NSColor.labelColor);
        value.alignment = NSTextAlignmentRight;
        value.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightSemibold];
        baseline += 21;
    }
}

- (void)credits:(NSDictionary *)row inView:(NSView *)view x:(CGFloat)x y:(CGFloat)y {
    NSString *source = row[@"credits_session"];
    NSPopUpButton *picker = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(x-4,y+29,156,29) pullsDown:NO];
    [picker addItemWithTitle:T("Tylko token","Token only")];
    picker.lastItem.representedObject = @"";
    for (NSDictionary *other in self.rows) {
        if (![other[@"kind"] isEqual:@"SessionKey"]) continue;
        NSMenuItem *session = [[NSMenuItem alloc] initWithTitle:other[@"name"] action:nil keyEquivalent:@""];
        session.representedObject = other[@"name"];
        [picker.menu addItem:session];
        if ([source isEqual:other[@"name"]]) [picker selectItem:session];
    }
    if (source.length && picker.indexOfSelectedItem == 0) {
        [picker addItemWithTitle:[@"⚠ " stringByAppendingString:source]];
        [picker selectItem:picker.lastItem];
        picker.lastItem.enabled = NO;
    }
    [picker.menu addItem:NSMenuItem.separatorItem];
    [picker addItemWithTitle:T("Dodaj sesję…","Add session…")];
    picker.target = self;
    picker.action = @selector(link:);
    picker.tag = [self.rows indexOfObjectIdenticalTo:row];
    picker.toolTip = T("Wybierz sesję tego samego konta i organizacji Claude.","Choose a session for the same Claude account and organization.");
    [picker setAccessibilityLabel:T("Źródło kredytów","Credit source")];
    label(view,T("Kredyty","Credits"),NSMakeRect(x,y+14,148,16),11,NSFontWeightMedium,NSColor.secondaryLabelColor);
    [view addSubview:picker];
}
- (void)link:(NSPopUpButton *)picker {
    if (self.busy || picker.tag >= self.rows.count) { [self render]; return; }
    NSDictionary *row = self.rows[picker.tag];
    NSString *source = picker.selectedItem.representedObject;
    if (!source) {
        [self render];
        [self edit:@"add" row:nil];
    } else if (![source isEqual:row[@"credits_session"]]) {
        [self send:@{@"op":@"set_credits_session",@"name":row[@"name"],@"session":source}];
    }
}

- (BOOL)removableCodex:(NSDictionary *)row {
    return [row[@"kind"] isEqual:@"Codex"] && [row[@"name"] hasPrefix:@"Codex · "] &&
           ![row[@"name"] isEqual:@"Codex · CODEX_HOME"];
}
- (NSDictionary *)linked:(NSDictionary *)row {
    for (NSDictionary *link in self.billing) {
        if ([link[@"name"] isEqual:row[@"name"]] && [link[@"kind"] isEqual:row[@"kind"]] &&
            [link[@"identity"] isEqual:row[@"billing_identity"]]) return link;
    }
    return nil;
}
- (BOOL)hasOptions:(NSDictionary *)row {
    return [self removableCodex:row] || [row[@"billing_identity"] isKindOfClass:NSString.class];
}
- (void)billingOption:(NSMenuItem *)item {
    NSDictionary *request = item.representedObject;
    if (![request[@"remove"] boolValue] || [request[@"link"][@"id"] length] != 36) {
        [self send:request];
        return;
    }
    NSAlert *alert = [NSAlert new];
    alert.messageText = T("Usunąć powiązanie API?","Remove API link?");
    alert.informativeText = T("Aplikacja wyczyści lokalną sesję rozliczeń tego konta.","This clears this account’s local billing session.");
    [alert addButtonWithTitle:T("Anuluj","Cancel")];
    [alert addButtonWithTitle:T("Usuń","Remove")].hasDestructiveAction = YES;
    [alert beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        if (result == NSAlertSecondButtonReturn) [self send:request];
    }];
}
- (void)listLinks:(NSButton *)button {
    if (self.busy) return;
    NSMenu *menu = [NSMenu new];
    for (NSDictionary *link in self.billing) {
        BOOL codex = [link[@"kind"] isEqual:@"Codex"];
        NSString *name = link[@"name"];
        if (codex && [link[@"identity"] containsString:@":"]) {
            NSString *user = [link[@"identity"] componentsSeparatedByString:@":"].lastObject;
            if (user.length) name = [NSString stringWithFormat:@"%@ · %@",name,user];
        }
        NSString *title = [NSString stringWithFormat:T("Odłącz %@ API · %@","Unlink %@ API · %@"),
                            codex ? @"OpenAI" : @"Claude",name];
        NSMenuItem *entry = [menu addItemWithTitle:title action:@selector(billingOption:) keyEquivalent:@""];
        entry.target = self;
        entry.representedObject = @{@"op":@"billing",@"remove":@YES,@"link":link};
    }
    [menu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,NSMaxY(button.bounds)) inView:button];
}
- (void)billingOptions:(NSDictionary *)row menu:(NSMenu *)menu {
    NSString *identity = row[@"billing_identity"];
    if (![identity isKindOfClass:NSString.class]) return;
    NSString *service = [row[@"kind"] isEqual:@"Codex"] ? @"OpenAI" : @"Claude";
    NSDictionary *current = [self linked:row];
    BOOL assigned = NO;
    for (NSDictionary *link in self.billing) if ([link[@"id"] isEqual:service]) assigned = YES;
    NSArray *keys = current ? @[current[@"id"]] : assigned ? @[NSUUID.UUID.UUIDString] : @[service,NSUUID.UUID.UUIDString];
    for (NSString *key in keys) {
        NSString *format = current ? T("Odłącz %@ API","Unlink %@ API") :
            [key isEqual:service] ? T("Przypisz główną sesję %@ API","Assign main %@ API session") :
                                    T("Dodaj osobne logowanie %@ API…","Add separate %@ API login…");
        NSMenuItem *entry = [menu addItemWithTitle:[NSString stringWithFormat:format,service]
                                           action:@selector(billingOption:) keyEquivalent:@""];
        entry.target = self;
        entry.representedObject = @{@"op":@"billing",@"remove":current ? @YES : @NO,
            @"link":@{@"kind":row[@"kind"],@"name":row[@"name"],@"identity":identity,@"id":key}};
    }
}
- (NSDictionary *)loginFor:(NSDictionary *)row {
    NSString *name = row[@"local_login"];
    if (![name isKindOfClass:NSString.class]) return nil;
    for (NSDictionary *other in self.rows) {
        if ([other[@"kind"] isEqual:@"ClaudeCode"] && ![other[@"hidden"] boolValue] &&
            [other[@"name"] isEqual:name]) return other;
    }
    return nil;
}
- (void)row:(NSDictionary *)row inView:(NSView *)group y:(CGFloat)y {
    CGFloat w = group.bounds.size.width;
    NSString *kind = row[@"kind"];
    BOOL vast = [kind isEqual:@"Vast"], router = [kind isEqual:@"OpenRouter"];
    BOOL zai = [kind isEqual:@"Zai"];
    BOOL codex = [kind isEqual:@"Codex"], hidden = [row[@"hidden"] boolValue];
    BOOL token = [kind isEqual:@"Token"];
    NSColor *accent = hidden ? NSColor.secondaryLabelColor : vast ? NSColor.systemGreenColor : router ? NSColor.systemIndigoColor : zai ? NSColor.systemPurpleColor : codex ? NSColor.systemBlueColor : NSColor.systemOrangeColor;
    AccountSurface *badge = [[AccountSurface alloc] initWithFrame:NSMakeRect(17,y+16,40,40)];
    badge.color = accent;
    [group addSubview:badge];
    NSImageView *image = [NSImageView imageViewWithImage:symbol(vast ? @"cpu" : router ? @"arrow.triangle.branch" : zai ? @"z.square.fill" : codex ? @"chevron.left.forwardslash.chevron.right" : @"sun.max.fill",21)];
    image.contentTintColor = accent;
    image.frame = NSMakeRect(4,4,32,32);
    [badge addSubview:image];
    NSDictionary *login = [self loginFor:row];
    if (login || (automatic(row) && !hidden && [row[@"billing_identity"] isKindOfClass:NSString.class])) {
        NSImageView *check = [NSImageView imageViewWithImage:symbol(@"checkmark.circle.fill",15)];
        check.frame = NSMakeRect(44,y+43,18,18);
        check.contentTintColor = NSColor.systemGreenColor;
        check.toolTip = T("Zalogowano lokalnie","Signed in locally");
        [check setAccessibilityLabel:check.toolTip];
        [group addSubview:check];
    }
    NSString *title = row[@"display_name"] ?: row[@"name"];
    if (codex && [title hasPrefix:@"Codex · "]) title = [title substringFromIndex:8];
    label(group,title,NSMakeRect(70,y+15,w-500,21),14,NSFontWeightSemibold,NSColor.labelColor);
    NSString *type = codex ? @"Codex CLI" : @"Claude Code";
    if (!automatic(row)) {
        NSString *store = [row[@"in_store"] boolValue] ? T("Pęk kluczy","Keychain") : T("Plik konfiguracji","Config file");
        type = [NSString stringWithFormat:@"%@  ·  %@",vast ? @"Vast.ai" : router ? @"OpenRouter" : zai ? @"Z.ai Coding Plan" : token ? T("Token OAuth","OAuth token") : @"sessionKey",store];
    }
    if ([self linked:row] || (login && [self linked:login])) type = [type stringByAppendingString:codex ? @" · OpenAI API" : @" · Claude API"];
    label(group,type,NSMakeRect(70,y+38,w-500,18),12,NSFontWeightRegular,NSColor.secondaryLabelColor);
    [self meters:(login && ![row[@"meters"] count] ? login : row) inView:group x:w-414 y:y];
    if (token) [self credits:row inView:group x:w-208 y:y];
    if (automatic(row)) {
        NSButton *b = button(group,hidden ? T("Pokaż","Show") : T("Ukryj","Hide"),NSMakeRect(w-155,y+20,102,32),self,@selector(toggle:));
        b.image = symbol(hidden ? @"eye" : @"eye.slash",12);
        b.imagePosition = NSImageLeading;
        b.tag = [self.rows indexOfObjectIdenticalTo:row];
    }
    if (!automatic(row) || [self hasOptions:row]) {
        NSButton *more = button(group,@"",NSMakeRect(w-49,y+20,34,32),self,@selector(options:));
        more.image = symbol(@"ellipsis.circle",17);
        more.imagePosition = NSImageOnly;
        more.bordered = NO;
        more.tag = [self.rows indexOfObjectIdenticalTo:row];
        more.toolTip = T("Opcje konta","Account options");
        [more setAccessibilityLabel:more.toolTip];
    }
}
- (void)render {
    CGFloat offset = self.list.contentView.bounds.origin.y;
    NSRect rect = self.window.contentView.bounds;
    CGFloat w = rect.size.width;
    AccountSurface *root = [[AccountSurface alloc] initWithFrame:rect];
    label(root,T("Konta","Accounts"),NSMakeRect(25,19,300,32),24,NSFontWeightBold,NSColor.labelColor);
    if (self.billing.count) {
        NSButton *links = button(root,T("Powiązania API","API links"),NSMakeRect(w-337,19,160,34),self,@selector(listLinks:));
        links.image = symbol(@"link",13);
        links.imagePosition = NSImageLeading;
    }
    NSButton *add = button(root,T("Dodaj konto","Add account"),NSMakeRect(w-171,17,150,38),self,@selector(add:));
    add.image = symbol(@"plus",13);
    add.imagePosition = NSImageLeading;
    add.bezelColor = NSColor.controlAccentColor;
    add.controlSize = NSControlSizeLarge;
    self.list = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,65,w,rect.size.height-104)];
    self.list.drawsBackground = NO;
    self.list.hasVerticalScroller = YES;
    self.list.scrollerStyle = NSScrollerStyleOverlay;
    AccountSurface *doc = [[AccountSurface alloc] initWithFrame:NSMakeRect(0,0,w,1)];
    CGFloat y = 5;
    NSMutableSet *merged = [NSMutableSet new];
    for (NSDictionary *row in self.rows) {
        NSDictionary *login = [self loginFor:row];
        if (login) [merged addObject:login[@"name"]];
    }
    for (int section=0;section<2;section++) {
        NSMutableArray *items = [NSMutableArray new];
        for (NSDictionary *row in self.rows) {
            if ([row[@"kind"] isEqual:@"ClaudeCode"] && [merged containsObject:row[@"name"]]) continue;
            if (automatic(row) == (section==0)) [items addObject:row];
        }
        if (!items.count) continue;
        NSString *heading = section ? T("Dodane ręcznie","Manually added") : T("Logowania lokalne","Local logins");
        label(doc,heading,NSMakeRect(26,y,w-52,20),13,NSFontWeightSemibold,NSColor.secondaryLabelColor);
        y += 25;
        AccountSurface *group = [[AccountSurface alloc] initWithFrame:NSMakeRect(22,y,w-44,72*items.count)];
        group.group = YES;
        [doc addSubview:group];
        CGFloat top = 0;
        for (NSDictionary *row in items) {
            if (top > 0) {
                NSBox *rule = [NSBox new];
                rule.boxType = NSBoxSeparator;
                rule.frame = NSMakeRect(70,top,group.bounds.size.width-86,1);
                [group addSubview:rule];
            }
            [self row:row inView:group y:top];
            top += 72;
        }
        y += top+19;
    }
    if (!self.rows.count) {
        label(doc,T("Dodaj konto lub zaloguj się w Claude Code albo Codex.","Add an account or sign in to Claude Code or Codex."),
            NSMakeRect(25,90,w-50,24),15,NSFontWeightMedium,NSColor.secondaryLabelColor).alignment = NSTextAlignmentCenter;
        y = 140;
    }
    [doc setFrameSize:NSMakeSize(w,y)];
    self.list.documentView = doc;
    [root addSubview:self.list];
    [self.list.contentView scrollToPoint:NSMakePoint(0,MIN(offset,MAX(0,y-self.list.bounds.size.height)))];
    [self.list reflectScrolledClipView:self.list.contentView];
    NSString *previous = self.message.stringValue;
    NSColor *previousColor = self.message.textColor;
    self.message = label(root,previous,NSMakeRect(26,rect.size.height-32,w-52,20),12,NSFontWeightRegular,previousColor ?: NSColor.secondaryLabelColor);
    self.window.contentView = root;
}
- (void)toggle:(NSButton *)sender {
    if (self.busy || sender.tag >= self.rows.count) return;
    NSDictionary *r = self.rows[sender.tag];
    [self send:@{@"op":[r[@"kind"] isEqual:@"Codex"] ? @"set_codex_hidden" : @"set_hidden",
                 @"name":r[@"name"],@"hidden":[r[@"hidden"] boolValue] ? @NO : @YES}];
}
- (void)options:(NSButton *)sender {
    if (self.busy || sender.tag >= self.rows.count) return;
    NSDictionary *r = self.rows[sender.tag];
    NSMenu *menu = [NSMenu new];
    NSDictionary *login = [self loginFor:r];
    if (login) {
        NSMenu *local = [NSMenu new];
        [self billingOptions:login menu:local];
        NSMenuItem *hide = [local addItemWithTitle:T("Ukryj logowanie lokalne","Hide local login")
            action:@selector(toggle:) keyEquivalent:@""];
        hide.target = self;
        hide.tag = [self.rows indexOfObjectIdenticalTo:login];
        [menu addItemWithTitle:@"Claude Code" action:nil keyEquivalent:@""].submenu = local;
    }
    [self billingOptions:r menu:menu];
    if (menu.numberOfItems && (!automatic(r) || [self removableCodex:r])) [menu addItem:NSMenuItem.separatorItem];
    NSArray *titles = @[T("Zmień nazwę…","Rename…"),T("Zmień klucz…","Replace key…"),T("Usuń konto…","Remove account…")];
    for (NSInteger i=automatic(r)?([self removableCodex:r]?2:3):0;i<3;i++) {
        if (i==2 && !automatic(r)) [menu addItem:NSMenuItem.separatorItem];
        NSMenuItem *item = [menu addItemWithTitle:titles[i] action:@selector(option:) keyEquivalent:@""];
        item.target = self;
        item.tag = i;
        item.representedObject = r;
    }
    [menu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,NSMaxY(sender.bounds)) inView:sender];
}
- (void)option:(NSMenuItem *)item {
    NSDictionary *r = item.representedObject;
    if (item.tag != 2) {
        [self edit:item.tag ? @"replace_key" : @"rename" row:r];
        return;
    }
    BOOL codex = [r[@"kind"] isEqual:@"Codex"];
    NSAlert *alert = [NSAlert new];
    alert.messageText = [NSString stringWithFormat:T("Usunąć konto „%@”?","Remove “%@”?"),r[@"name"]];
    alert.informativeText = codex ? T("Pliki profilu Codex pozostaną na dysku.","The Codex profile files will stay on disk.")
        : T("Aplikacja usunie zapisany klucz i powiązania kredytów.","The saved key and its credit links will be removed.");
    if ([self linked:r]) alert.informativeText = [alert.informativeText stringByAppendingString:
        T(" Osobna sesja rozliczeń API zostanie usunięta."," The separate API billing session will be cleared.")];
    [alert addButtonWithTitle:T("Anuluj","Cancel")];
    [alert addButtonWithTitle:T("Usuń","Remove")].hasDestructiveAction = YES;
    [alert beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
        if (result == NSAlertSecondButtonReturn)
            [self send:@{@"op":codex ? @"remove_codex" : [@[@"Zai",@"Vast",@"OpenRouter"] containsObject:r[@"kind"]] ? @"remove_api" : @"remove",
                         @"provider":r[@"kind"],@"name":r[@"name"]}];
    }];
}
- (void)add:(id)sender { [self edit:@"add" row:nil]; }
- (void)chooseFolder:(id)sender {
    NSOpenPanel *panel = NSOpenPanel.openPanel;
    panel.canChooseDirectories = YES;
    panel.canChooseFiles = NO;
    panel.showsHiddenFiles = YES;
    [panel beginSheetModalForWindow:self.sheet completionHandler:^(NSModalResponse result){
        if (result == NSModalResponseOK) self.pathField.stringValue = panel.URL.path;
    }];
}
- (void)serviceChanged:(id)sender {
    BOOL codex = self.service.selectedSegment == 1;
    BOOL zai = self.service.selectedSegment == 2;
    self.secret.placeholderString = zai ? T("Klucz API Z.ai","Z.ai API key") : T("sessionKey lub token OAuth","sessionKey or OAuth token");
    self.secret.stringValue = self.pathField.stringValue = @"";
    self.secret.hidden = codex;
    self.pathField.hidden = self.browse.hidden = !codex;
    self.inputTitle.stringValue = zai ? T("Klucz API Z.ai","Z.ai API key") : codex ? T("Folder profilu Codex","Codex profile folder") : T("Klucz Claude","Claude key");
    self.hint.stringValue = zai ?
        T("Podaj nazwę konta i klucz API z platform.z.ai dla GLM Coding Plan. Klucz trafi do pęku kluczy Maca.",
          "Enter an account name and a GLM Coding Plan API key from platform.z.ai. The key is saved in your Mac’s Keychain.") : codex ?
        T("Wybierz zaufany folder CODEX_HOME z aktywnym logowaniem przez ChatGPT.",
          "Choose a trusted CODEX_HOME folder already signed in with ChatGPT.") :
        T("Użyj tokenu z polecenia claude setup-token lub klucza sessionKey z claude.ai. Klucz trafi do pęku kluczy Maca.",
          "Use a token from claude setup-token or a sessionKey from claude.ai. The key is saved in your Mac’s Keychain.");
    if (self.service.selectedSegment >= 3) {
        BOOL vast = self.service.selectedSegment == 3;
        self.inputTitle.stringValue = vast ? T("Klucz API Vast.ai","Vast.ai API key") : T("Klucz OpenRouter","OpenRouter key");
        self.secret.placeholderString = vast ? @"Vast.ai API key" : @"Management Key / API key";
        self.hint.stringValue = vast ?
            T("Podaj nazwę konta i klucz API z dostępem do odczytu salda Vast.ai. Klucz trafi do pęku kluczy Maca.",
              "Enter a name and a Vast.ai API key with permission to read the account balance. The key is saved in Keychain.") :
            T("Management Key pokazuje saldo konta. Zwykły klucz API pokazuje wydatki i dostępny limit tego klucza.",
              "A Management Key shows the account balance. A regular API key shows its spending and remaining limit.");
    }
    self.feedback.stringValue = @"";
    [self.sheet makeFirstResponder:self.nameField];
}
- (void)edit:(NSString *)operation row:(NSDictionary *)row {
    if (self.busy || self.window.attachedSheet) return;
    self.editing = row;
    self.operation = operation;
    BOOL add = [operation isEqual:@"add"];
    BOOL rename = [operation isEqual:@"rename"];
    CGFloat height = add ? 386 : rename ? 218 : 278;
    self.sheet = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,500,height) styleMask:NSWindowStyleMaskTitled
        backing:NSBackingStoreBuffered defer:NO];
    self.sheet.releasedWhenClosed = NO;
    AccountSurface *root = [[AccountSurface alloc] initWithFrame:NSMakeRect(0,0,500,height)];
    self.sheet.contentView = root;
    NSString *title = add ? T("Dodaj konto","Add account") : rename ? T("Zmień nazwę","Rename account") : T("Zmień klucz","Replace key");
    label(root,title,NSMakeRect(24,18,452,28),20,NSFontWeightSemibold,NSColor.labelColor);
    CGFloat y = 55;
    if (add) {
        self.service = [NSSegmentedControl segmentedControlWithLabels:@[@"Claude",@"Codex",@"Z.ai",@"Vast.ai",@"OpenRouter"] trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(serviceChanged:)];
        self.service.selectedSegment = 0;
        self.service.frame = NSMakeRect(21,y,458,32);
        [root addSubview:self.service];
        y += 46;
    } else {
        label(root,row[@"name"],NSMakeRect(24,y,452,21),13,NSFontWeightRegular,NSColor.secondaryLabelColor);
        y += 25;
    }
    if (add || rename) {
        if (add) {
            label(root,T("Nazwa konta","Account name"),NSMakeRect(24,y,450,18),13,NSFontWeightMedium,NSColor.labelColor);
            y += 21;
        }
        self.nameField = [[NSTextField alloc] initWithFrame:NSMakeRect(24,y,452,29)];
        self.nameField.placeholderString = T("Np. Praca","For example, Work");
        self.nameField.stringValue = rename ? row[@"name"] : @"";
        self.nameField.usesSingleLineMode = YES;
        self.nameField.controlSize = NSControlSizeLarge;
        [root addSubview:self.nameField];
        y += 43;
    }
    if (!rename) {
        self.inputTitle = label(root,T("Nowy klucz","New key"),NSMakeRect(24,y,452,19),13,NSFontWeightMedium,NSColor.labelColor);
        y += 21;
        self.secret = [[NSSecureTextField alloc] initWithFrame:NSMakeRect(24,y,452,29)];
        self.secret.placeholderString = add ? T("sessionKey lub token OAuth","sessionKey or OAuth token") :
            [row[@"kind"] isEqual:@"Vast"] ? @"Vast.ai API key" :
            [row[@"kind"] isEqual:@"OpenRouter"] ? @"Management Key / API key" :
            [row[@"kind"] isEqual:@"Zai"] ? T("Klucz API Z.ai","Z.ai API key") :
            [row[@"kind"] isEqual:@"Token"] ? @"sk-ant-oat…" : @"sk-ant-sid…";
        self.secret.controlSize = NSControlSizeLarge;
        [root addSubview:self.secret];
        if (add) {
            self.pathField = [[NSTextField alloc] initWithFrame:NSMakeRect(24,y,358,29)];
            self.pathField.placeholderString = @"CODEX_HOME";
            self.pathField.usesSingleLineMode = YES;
            self.pathField.controlSize = NSControlSizeLarge;
            [root addSubview:self.pathField];
            self.browse = button(root,T("Wybierz…","Browse…"),NSMakeRect(385,y-1,96,32),self,@selector(chooseFolder:));
        }
        self.hint = label(root,[self linked:row] ? T("Zmiana klucza odłączy API i usunie osobną sesję rozliczeń.","Changing the key unlinks the API and clears its separate billing session.") :
            T("Obecny klucz pozostanie aktywny do czasu sprawdzenia nowego.","The current key stays active until the new one is verified."),
            NSMakeRect(24,y+36,452,42),12,NSFontWeightRegular,NSColor.secondaryLabelColor);
        self.hint.lineBreakMode = NSLineBreakByWordWrapping;
        self.hint.maximumNumberOfLines = 2;
    }
    self.feedback = label(root,@"",NSMakeRect(24,height-99,452,39),12,NSFontWeightRegular,NSColor.systemRedColor);
    self.feedback.lineBreakMode = NSLineBreakByWordWrapping;
    self.feedback.maximumNumberOfLines = 2;
    self.cancel = button(root,T("Anuluj","Cancel"),NSMakeRect(267,height-50,106,32),self,@selector(dismiss:));
    self.cancel.keyEquivalent = @"\033";
    self.save = button(root,add ? T("Dodaj","Add") : T("Zapisz","Save"),NSMakeRect(373,height-50,106,32),self,@selector(submit:));
    self.save.keyEquivalent = @"\r";
    [self.window beginSheet:self.sheet completionHandler:nil];
    if (add) [self serviceChanged:nil];
    else [self.sheet makeFirstResponder:rename ? self.nameField : self.secret];
}
- (void)dismiss:(id)sender {
    if (self.busy) return;
    [self.window endSheet:self.sheet];
    self.secret.stringValue = @"";
    self.secret = nil;
    self.sheet = nil;
    self.service = nil;
    self.pathField = self.nameField = nil;
    self.feedback = self.hint = self.inputTitle = nil;
    self.browse = self.cancel = self.save = nil;
    self.editing = nil; self.organizations = nil;
    self.operation = nil;
}
- (void)submit:(id)sender {
    NSMutableDictionary *request = [@{@"op":self.operation,@"name":self.editing[@"name"] ?: self.nameField.stringValue} mutableCopy];
    if (self.editing) request[@"kind"] = self.editing[@"kind"];
    if ([self.operation isEqual:@"rename"]) request[@"to"] = self.nameField.stringValue;
    else if (self.service.selectedSegment == 1) {
        request[@"op"] = @"add_codex";
        request[@"home"] = self.pathField.stringValue;
    } else {
        if (self.service.selectedSegment >= 2) {
            request[@"op"] = @"add_api";
            request[@"provider"] = @[@"Zai",@"Vast",@"OpenRouter"][self.service.selectedSegment - 2];
        }
        request[@"key"] = self.secret.stringValue;
        if (self.organizations) {
            NSString *org = self.organizations.selectedItem.representedObject;
            if (!org) return;
            request[@"org_id"] = org;
        }
    }
    [self send:request];
}
- (void)receive:(NSDictionary *)event {
    if ([event[@"msg"] isEqual:@"rows"]) {
        self.pl = [event[@"language"] isEqual:@"pl"];
        self.rows = event[@"rows"];
        self.billing = event[@"billing"];
        [self render];
    } else if ([event[@"msg"] isEqual:@"focus"]) {
        [NSApp activateIgnoringOtherApps:YES];
        [self.window makeKeyAndOrderFront:nil];
        if ([event[@"add_form"] boolValue]) [self add:nil];
    } else if ([event[@"msg"] isEqual:@"result"]) {
        self.busy = NO;
        NSDictionary *result = event[@"result"];
        NSString *text = result[@"text"];
        BOOL error = [result[@"error"] boolValue];
        NSArray *orgs = result[@"organizations"];
        if (self.sheet && (error || orgs.count)) {
            self.save.enabled = self.cancel.enabled = YES;
            if (orgs.count) {
                [self.organizations removeFromSuperview];
                self.hint.hidden = YES;
                self.organizations = [[NSPopUpButton alloc] initWithFrame:self.hint.frame pullsDown:NO];
                [self.organizations addItemWithTitle:text];
                self.organizations.lastItem.enabled = NO;
                for (NSArray *pair in orgs) {
                    [self.organizations addItemWithTitle:[NSString stringWithFormat:@"%@ · %@",pair[1],pair[0]]];
                    self.organizations.lastItem.representedObject = pair[0];
                }
                [self.sheet.contentView addSubview:self.organizations];
                self.feedback.stringValue = @"";
            } else {
                [self.organizations removeFromSuperview];
                self.organizations = nil;
                self.hint.hidden = NO;
                self.nameField.editable = self.secret.editable = self.pathField.editable = YES;
                self.service.enabled = self.browse.enabled = YES;
                self.feedback.textColor = NSColor.systemRedColor;
                self.feedback.stringValue = text;
                self.feedback.toolTip = text;
            }
        } else {
            if (self.sheet) [self dismiss:nil];
            self.message.textColor = error ? NSColor.systemRedColor : NSColor.secondaryLabelColor;
            self.message.stringValue = text;
            self.message.toolTip = text;
            if (error) [self render];
        }
    }
}
@end

int accounts_run(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        Accounts *accounts = [Accounts new];
        [accounts start];
        NSMenu *bar = [NSMenu new];
        NSMenu *edit = [NSMenu new];
        for (NSArray *spec in @[@[@"Cut",@"cut:",@"x"],@[@"Copy",@"copy:",@"c"],@[@"Paste",@"paste:",@"v"],@[@"Select All",@"selectAll:",@"a"]])
            [edit addItemWithTitle:spec[0] action:NSSelectorFromString(spec[1]) keyEquivalent:spec[2]];
        [bar addItemWithTitle:@"Edit" action:nil keyEquivalent:@""].submenu = edit;
        NSApp.mainMenu = bar;
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
            char *line = NULL;
            size_t capacity = 0;
            while (getline(&line,&capacity,stdin) >= 0) {
                @autoreleasepool {
                    NSData *data = [NSData dataWithBytes:line length:strlen(line)];
                    NSDictionary *event = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
                    if (event) dispatch_async(dispatch_get_main_queue(), ^{ [accounts receive:event]; });
                }
            }
            free(line);
            dispatch_async(dispatch_get_main_queue(), ^{ [NSApp terminate:nil]; });
        });
        [NSApp run];
    }
    return 0;
}
