// Independent, narrow declarations for the calls emitted by this fixture.
@class NSString;
__attribute__((objc_root_class)) @interface XCTestCase
- (void)recordFailureWithDescription:(NSString *)description
                              inFile:(NSString *)file
                              atLine:(unsigned long)line
                            expected:(_Bool)expected;
@end

#ifndef SAMPLE
#define SAMPLE 7
#endif
#ifndef CASE_CLASS
#define CASE_CLASS GaugeTests
#endif
#ifndef CASE_METHOD
#define CASE_METHOD testReading
#endif
static volatile int reading = SAMPLE;

@interface CASE_CLASS : XCTestCase
@end

#if defined(EXTRA_MESSAGE)
@interface XCTestCase (FixtureOnly)
- (void)unavailableOperation;
@end
#endif

@implementation CASE_CLASS
- (void)CASE_METHOD {
    if ((reading * 3 + 1) != 22) {
        [self recordFailureWithDescription:@"reading out of range"
                                    inFile:@"Cases.m"
                                    atLine:__LINE__
                                  expected:1];
    }
}

- (void)testControl {
    if (reading < 0) {
        [self recordFailureWithDescription:@"negative reading"
                                    inFile:@"Cases.m"
                                    atLine:__LINE__
                                  expected:1];
    }
#if defined(EXTRA_MESSAGE)
    [self unavailableOperation];
#elif defined(SPIN)
    while (reading) {}
#endif
}

#if defined(SETUP)
- (void)setUp {}
#endif
@end
