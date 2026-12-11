#import <XCTest/XCTest.h>

@interface NSString
- (const char *)UTF8String;
@end

@interface XCUIElement
- (void)tap;
- (NSString *)label;
@end

@interface XCUIElementQuery
- (XCUIElement *)objectForKeyedSubscript:(NSString *)label;
- (XCUIElement *)element;
@end

@interface XCUIApplication
+ (instancetype)alloc;
- (instancetype)init;
- (void)launch;
- (void)terminate;
- (XCUIElementQuery *)buttons;
@end

#ifndef BUTTON_QUERY
#define BUTTON_QUERY "Send signal"
#endif
#ifndef EXPECTED_LABEL
#define EXPECTED_LABEL "Stop signal"
#endif
#ifndef TEST_METHOD
#define TEST_METHOD testTappingSignalChangesButtonLabel
#endif

static __attribute__((noinline)) _Bool textMatches(const char *actual, const char *expected) {
    while (*actual && *actual == *expected) {
        ++actual;
        ++expected;
    }
    return *actual == *expected;
}

@interface SignalBoardUITests : XCTestCase
@end

@implementation SignalBoardUITests
- (void)TEST_METHOD {
    XCUIApplication *app = [[XCUIApplication alloc] init];
    [app launch];
#ifdef PROBE_UNSUPPORTED
    [app terminate];
#endif
    XCUIElement *button = [app buttons][@BUTTON_QUERY];
    [button tap];
    NSString *updated = [[[app buttons] element] label];
    XCTAssertTrue(textMatches([updated UTF8String], EXPECTED_LABEL),
                  @"The selected button should show its updated label");
}

#ifdef SECOND_METHOD
- (void)testFreshWindow {
    XCUIApplication *app = [[XCUIApplication alloc] init];
    [app launch];
    XCUIElement *button = [[app buttons] element];
    XCTAssertTrue(textMatches([[button label] UTF8String], BUTTON_QUERY), @"Expected the initial label");
}
#endif
@end
