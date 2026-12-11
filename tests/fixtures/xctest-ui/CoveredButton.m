#import "ui.h"

@interface Target : NSObject
- (void)pressed;
@end

@implementation Target
- (void)pressed {}
@end

int main(void) {
    CGRect frame = [[UIScreen mainScreen] bounds];
    UIWindow *window = [[UIWindow alloc] initWithFrame:frame];
    Target *target = [[Target alloc] init];
    for (int i = 0; i < 2; ++i) {
        UIButton *button = [UIButton buttonWithType:UIButtonTypeSystem];
        [button setFrame:frame];
        [button setTitle:i ? @"Over" : @"Under" forState:UIControlStateNormal];
        [button addTarget:target action:@selector(pressed) forControlEvents:UIControlEventTouchUpInside];
        [window addSubview:button];
    }
    [window makeKeyAndVisible];
    return 0;
}
