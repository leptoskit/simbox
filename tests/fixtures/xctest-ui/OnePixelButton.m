#import "ui.h"

@interface Target : NSObject
- (void)pressed:(UIButton *)sender;
@end

@implementation Target
- (void)pressed:(UIButton *)sender {
    [sender setTitle:@"Stop signal" forState:UIControlStateNormal];
}
@end

int main(void) {
    UIWindow *window = [[UIWindow alloc] initWithFrame:[[UIScreen mainScreen] bounds]];
    UIButton *button = [UIButton buttonWithType:UIButtonTypeSystem];
    [button setFrame:(CGRect){{101, 37}, {1, 1}}];
    [button setTitle:@"Send signal" forState:UIControlStateNormal];
    [button addTarget:[[Target alloc] init] action:@selector(pressed:) forControlEvents:UIControlEventTouchUpInside];
    [window addSubview:button];
    [window makeKeyAndVisible];
    return 0;
}
