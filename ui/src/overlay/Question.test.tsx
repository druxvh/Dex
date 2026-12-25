import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import type { Command } from "../bindings/Command";
import { Question } from "./Question";

afterEach(cleanup);

function ask(command: Command) {
  render(
    <Question
      record={{
        id: 1,
        action: { type: "run_command", command },
        summary: `Run “${command.program}”`,
        status: { type: "awaiting_approval", reason: "runs_command" },
      }}
    />,
  );
}

it("shows every character of the longest command", () => {
  const line = `rm -r ${"a".repeat(294)}`;
  ask({ program: "rm", arguments: ["-r", "a".repeat(294)], folder: "~", line });
  screen.getByText(line);
  screen.getByText(/can change something/);
  expect(screen.queryByText(/^in /)).toBeNull();
});

it("says where a command runs, unless that is the user's own folder", () => {
  ask({ program: "ls", arguments: [], folder: "~/Projects", line: "ls" });
  screen.getByText("in ~/Projects");
});
