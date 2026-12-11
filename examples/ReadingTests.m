// SPDX-License-Identifier: Unlicense
#import <XCTest/XCTest.h>

#ifndef READING
#define READING 7
#endif

static volatile int reading = READING;

@interface ReadingTests : XCTestCase
@end

@implementation ReadingTests
- (void)testReading {
    volatile int leftEvaluations = 0;
    volatile int rightEvaluations = 0;

    XCTAssertEqual((++leftEvaluations, reading), (++rightEvaluations, 7),
                   @"the sampled reading must be seven");
    XCTAssertTrue(reading == 7, @"truth check ran after equality");
    XCTAssertFalse(reading == 8);
    XCTAssertEqual(leftEvaluations, 1, @"left operand must run exactly once");
    XCTAssertEqual(rightEvaluations, 1, @"right operand must run exactly once");
}

- (void)testControl {
    XCTAssertTrue(reading);
}
@end
