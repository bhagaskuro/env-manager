import { expect, test } from "vitest";
import { AutoUnlock } from "./autoUnlock";

function setup() {
  let asked = 0;
  let time = 0;
  let answer = () => {};
  const auto = new AutoUnlock(
    () => {
      asked++;
      return new Promise((done) => (answer = done));
    },
    () => time,
  );
  return {
    auto,
    asked: () => asked,
    async answer() {
      answer();
      await new Promise((done) => setTimeout(done));
    },
    wait: (ms: number) => (time += ms),
  };
}

test("asks once when someone is there after it locked by itself", async () => {
  const { auto, asked, answer } = setup();
  auto.present();
  expect(asked()).toBe(0);
  auto.locked();
  auto.present();
  auto.present();
  expect(asked()).toBe(1);
  await answer();
  auto.present();
  expect(asked()).toBe(1);
});

test("stays quiet after a cancel until the person has been away", async () => {
  const { auto, asked, answer, wait } = setup();
  auto.locked();
  auto.present();
  // The dialog takes the focus and gives it back, in either order with the answer.
  auto.left();
  await answer();
  auto.left();
  auto.present();
  expect(asked()).toBe(1);
  wait(2000);
  auto.present();
  expect(asked()).toBe(1);
  auto.left();
  auto.present();
  expect(asked()).toBe(2);
});

test("doesn’t ask right after Lock Now, but does on the next visit", () => {
  const { auto, asked } = setup();
  auto.lockingByHand();
  auto.locked();
  auto.present();
  expect(asked()).toBe(0);
  auto.left();
  auto.present();
  expect(asked()).toBe(1);
});

test("asks again when the screen locked while it was asking", async () => {
  const { auto, asked, answer } = setup();
  auto.locked();
  auto.present();
  auto.locked();
  await answer();
  auto.present();
  expect(asked()).toBe(2);
});
