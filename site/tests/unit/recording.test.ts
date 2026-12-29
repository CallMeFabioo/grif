import { expect, test } from "vite-plus/test";
import { areaBetween, isLargeEnough, MAX_SECONDS, Recording } from "../../src/demo/recording";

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
  recording.advance(MAX_SECONDS / 2);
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
