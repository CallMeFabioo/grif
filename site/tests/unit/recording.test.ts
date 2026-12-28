import { expect, test } from "vite-plus/test";
import {
  areaBetween,
  isLargeEnough,
  MAX_SECONDS,
  placeBar,
  Recording,
} from "../../src/demo/recording";

test("a pause leaves no gap in the recording", () => {
  const recording = new Recording();
  recording.start(1);
  recording.advance(3);
  recording.start(10);
  recording.advance(11);
  expect(recording.duration).toBe(3);
  expect([0, 1.5, 2, 2.5].map((time) => recording.at(time))).toEqual([1, 2.5, 10, 10.5]);
});

test("the recording repeats after its end", () => {
  const recording = new Recording();
  recording.start(5);
  recording.advance(7);
  expect(recording.at(2)).toBe(5);
  expect(recording.at(5)).toBe(6);
});

test("an empty recording shows the moment it started", () => {
  const recording = new Recording();
  expect(recording.at(1)).toBe(0);
  recording.start(4);
  expect(recording.at(1)).toBe(4);
});

test("the limit counts only recorded time", () => {
  const recording = new Recording();
  recording.start(0);
  recording.advance(40);
  expect(recording.full).toBe(false);
  recording.start(100);
  recording.advance(150);
  expect(recording.full).toBe(true);
  expect(recording.duration).toBe(MAX_SECONDS);
});

test("a drag in any direction gives the same area", () => {
  const area = { x: 10, y: 20, w: 90, h: 60 };
  expect(areaBetween([10, 20], [100, 80])).toEqual(area);
  expect(areaBetween([100, 80], [10, 20])).toEqual(area);
  expect(isLargeEnough(area)).toBe(true);
  expect(isLargeEnough(areaBetween([10, 20], [30, 90]))).toBe(false);
});

test("on a narrow phone, the controls don't cover the shop's button", () => {
  const shop = { x: 40, y: 40, w: 400, h: 312 };
  const button = 314;
  for (const width of [272, 312, 342]) {
    const { top } = placeBar(shop, width, { w: 254, h: 52 });
    expect(top).toBeGreaterThan((button * width) / 720);
  }
});

test("the controls stay on the stage", () => {
  const bar = { w: 280, h: 52 };
  const corners = [
    { x: 40, y: 40, w: 400, h: 312 },
    { x: 600, y: 300, w: 117, h: 144 },
    { x: 3, y: 3, w: 714, h: 441 },
    { x: 3, y: 3, w: 50, h: 40 },
  ];
  for (const width of [300, 342, 560, 720]) {
    for (const area of corners) {
      const { left, top } = placeBar(area, width, bar);
      expect(left).toBeGreaterThanOrEqual(0);
      expect(left + bar.w).toBeLessThanOrEqual(width);
      expect(top).toBeGreaterThanOrEqual(0);
      expect(top + bar.h).toBeLessThanOrEqual((width * 2) / 3);
    }
  }
});
