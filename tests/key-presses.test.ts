import { expect, test } from "bun:test";
import { KeyPresses } from "../src/ui/keyPresses.ts";

function keyboard() {
  const keys = new KeyPresses();
  const notes: number[] = [];
  return {
    notes,
    press: (key: string | number, midi: number) => keys.press(key, midi, (n) => notes.push(n)),
    lift: (key: string | number) => keys.release(key, (n) => notes.push(-n)),
    blur: () => keys.releaseAll((n) => notes.push(-n)),
  };
}

test("blur releases pointer and letter notes once, even when pointer-up is lost", () => {
  const { press, lift, blur, notes } = keyboard();
  press(1, 52);
  press("d", 52);
  press(2, 55);
  press("h", 57);
  blur();
  lift(1);
  lift("d");
  blur();
  expect(notes).toEqual([52, 55, 57, -52, -55, -57]);
  press(2, 60);
  lift(2);
  expect(notes.slice(-2)).toEqual([60, -60]);
});

test("same pitch held by letters and pointers ends only on the last release or cancel", () => {
  for (const owners of [["d", 2, 3], [2, 3, "d"]]) {
    const { press, lift, notes } = keyboard();
    for (const owner of owners) press(owner, 52);
    lift(owners[0]);
    lift(owners[1]);
    expect(notes).toEqual([52]);
    lift(owners[2]);
    expect(notes).toEqual([52, -52]);
  }
});

test("redrawing the octave does not repitch a held key or steal the other notes", () => {
  const { press, lift, notes } = keyboard();
  press("a", 48);
  press(1, 52);
  press("a", 60);
  press("d", 64);
  lift(1);
  lift("a");
  lift("d");
  expect(notes).toEqual([48, 52, 64, -52, -48, -64]);
});
