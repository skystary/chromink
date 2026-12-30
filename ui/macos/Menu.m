#import <AppKit/AppKit.h>

// Command identifiers are shared with the controller dispatch in menu.rs.
static NSMenu *submenu(NSMenu *main, NSString *title) {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:title];
    NSMenuItem *root = [NSMenuItem new];
    root.submenu = menu;
    [main addItem:root];
    return menu;
}

static void command(NSMenu *menu, NSView *target, NSString *label, NSString *key,
                    NSEventModifierFlags flags, NSInteger tag) {
    NSMenuItem *item = [menu addItemWithTitle:label action:NSSelectorFromString(@"menuAction:") keyEquivalent:key];
    item.keyEquivalentModifierMask = flags;
    item.target = target;
    item.tag = tag;
}

void ink_install_menu(NSView *view) {
    NSMenu *main = [NSMenu new];
    const NSEventModifierFlags cmd = NSEventModifierFlagCommand;

    NSMenu *app_menu = submenu(main, @"Chromink");
    command(app_menu, view, @"关于 Chromink · 描彩", @"", 0, 7);
    [app_menu addItem:NSMenuItem.separatorItem];
    command(app_menu, view, @"设置…", @",", cmd, 6);
    [app_menu addItem:NSMenuItem.separatorItem];
    command(app_menu, view, @"隐藏 Chromink", @"h", cmd, 25);
    [app_menu addItem:NSMenuItem.separatorItem];
    command(app_menu, view, @"退出 Chromink", @"q", cmd, 9);

    NSMenu *file = submenu(main, @"文件");
    command(file, view, @"打开…", @"o", cmd, 1);
    command(file, view, @"关闭", @"w", cmd, 2);
    [file addItem:NSMenuItem.separatorItem];
    command(file, view, @"保存", @"s", cmd, 3);
    command(file, view, @"另存为…", @"s", cmd | NSEventModifierFlagShift, 4);
    [file addItem:NSMenuItem.separatorItem];
    command(file, view, @"打印…", @"p", cmd, 5);

    NSMenu *edit = submenu(main, @"编辑");
    command(edit, view, @"撤销", @"z", cmd, 10);
    command(edit, view, @"重做", @"z", cmd | NSEventModifierFlagShift, 11);
    [edit addItem:NSMenuItem.separatorItem];
    [edit addItemWithTitle:@"剪切" action:@selector(cut:) keyEquivalent:@"x"];
    [edit addItemWithTitle:@"复制" action:@selector(copy:) keyEquivalent:@"c"];
    [edit addItemWithTitle:@"粘贴" action:@selector(paste:) keyEquivalent:@"v"];
    [edit addItemWithTitle:@"全选" action:@selector(selectAll:) keyEquivalent:@"a"];
    [edit addItem:NSMenuItem.separatorItem];
    command(edit, view, @"复制图片信息", @"c", cmd | NSEventModifierFlagOption, 23);

    NSMenu *view_menu = submenu(main, @"显示");
    command(view_menu, view, @"适应窗口 / 1:1", @"0", cmd, 12);
    command(view_menu, view, @"进入全屏幕", @"f", cmd | NSEventModifierFlagControl, 13);
    command(view_menu, view, @"无边框显示", @"e", cmd | NSEventModifierFlagShift, 14);
    command(view_menu, view, @"窗口置顶", @"t", cmd | NSEventModifierFlagOption, 15);
    [view_menu addItem:NSMenuItem.separatorItem];
    command(view_menu, view, @"图库", @"b", cmd, 16);
    command(view_menu, view, @"裁剪", @"y", cmd | NSEventModifierFlagShift, 17);
    command(view_menu, view, @"透视校正", @"r", cmd | NSEventModifierFlagShift, 18);
    command(view_menu, view, @"滤镜", @"q", cmd | NSEventModifierFlagShift, 19);
    command(view_menu, view, @"快速分类", @"v", cmd | NSEventModifierFlagShift, 20);

    NSMenu *window = submenu(main, @"窗口");
    command(window, view, @"最小化", @"m", cmd, 21);
    command(window, view, @"缩放", @"", 0, 22);

    NSMenu *help = submenu(main, @"帮助");
    command(help, view, @"快捷键", @"/", cmd | NSEventModifierFlagShift, 8);
    command(help, view, @"Chromink 主页", @"", 0, 24);
    NSApp.mainMenu = main;
}
