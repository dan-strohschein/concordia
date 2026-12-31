// What is typed in a box outlives the answer to the change sent before it (M22 22.4d).
import { fireEvent, render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";

import { ValueField } from "../../src/behavior/ValueField";
import { number } from "../../src/behavior/values";
import { DraftField } from "../../src/ui/Field";

const BOXES = {
  DraftField: (value: number, send: (v: unknown) => void) => (
    <DraftField label="Speed" shown={String(value)} parse={Number} onCommit={send} />
  ),
  ValueField: (value: number, send: (v: unknown) => void) => (
    <ValueField label="Speed" kind={number} value={value} onCommit={send} />
  ),
};
const type = (text: string) => fireEvent.change(screen.getByLabelText("Speed"), { target: { value: text } });
const enter = () => fireEvent.keyDown(screen.getByLabelText("Speed"), { key: "Enter" });

test.each(Object.entries(BOXES))("%s_keeps_what_is_typed_when_the_last_change_is_answered", (_, box) => {
  const send = vi.fn();
  const { rerender } = render(box(5.5, send));
  type("6");
  enter();
  type("7");
  rerender(box(6, send));
  expect(screen.getByLabelText("Speed")).toHaveProperty("value", "7");
  enter();
  expect(send.mock.calls).toEqual([[6], [7]]);
});

test.each(Object.entries(BOXES))("%s_drops_what_is_typed_when_someone_else_changes_the_value", (_, box) => {
  const { rerender } = render(box(5.5, vi.fn()));
  type("7");
  rerender(box(2, vi.fn()));
  expect(screen.getByLabelText("Speed")).toHaveProperty("value", "2");
});

test("unreadable_text_and_its_reason_outlive_the_answer_and_go_together", () => {
  const { rerender } = render(BOXES.ValueField(5.5, vi.fn()));
  type("6");
  enter();
  type("fast");
  enter();
  rerender(BOXES.ValueField(6, vi.fn()));
  expect(screen.getByLabelText("Speed")).toHaveProperty("value", "fast");
  expect(screen.getByRole("alert")).toHaveProperty("textContent", "Type a number.");
  rerender(BOXES.ValueField(2, vi.fn()));
  expect(screen.getByLabelText("Speed")).toHaveProperty("value", "2");
  expect(screen.queryByRole("alert")).toBeNull();
});
