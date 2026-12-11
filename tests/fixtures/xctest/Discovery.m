// Independent SDK-free hierarchy with the root metaclass used by real suites.
__attribute__((objc_root_class)) @interface NSObject {
    Class isa;
}
@end
@interface XCTestCase : NSObject
@end

#ifndef CASE_CLASS
#define CASE_CLASS CompassTests
#endif
#ifndef CASE_METHOD
#define CASE_METHOD testNorth
#endif
@interface CASE_CLASS : XCTestCase
@end

@implementation CASE_CLASS
- (void)CASE_METHOD {}
- (void)testSouth {}
- (void)setUp {}
- (int)testWithReturnValue { return 1; }
- (void)testWithArgument:(int)value { (void)value; }
@end
