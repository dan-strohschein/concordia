// The title bar: brand, menus, the open scene's file, who is working, questions waiting, errors,
// then the run controls (passed in as children).
import { Badge } from "../ui/Badge";
import { MenuBar, type Menu } from "./MenuBar";
import "./shell.css";

interface Props {
  menus: Menu[];
  /** The open scene's file name, if any. */
  sceneFile: string | undefined;
  /** Agents working a task now. */
  agents: number;
  /** Escalated questions waiting for the crew. */
  questions: number;
  error: string | undefined;
  children: React.ReactNode;
}

const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

export function TitleBar({ menus, sceneFile, agents, questions, error, children }: Props) {
  return (
    <header className="cn-titlebar" style={{ gridColumn: "1 / 4" }}>
      <span className="cn-brand">CONCORDIA</span>
      <MenuBar menus={menus} />
      <span className="cn-scene-file">{sceneFile ?? ""}</span>
      {agents > 0 && (
        <span className="cn-agent-chip" data-agent="true">
          {plural(agents, "agent")} working
        </span>
      )}
      {questions > 0 && (
        <Badge colour="var(--c-amber)" label={plural(questions, "escalated question")}>
          {plural(questions, "question")}
        </Badge>
      )}
      {error !== undefined && (
        <span role="alert" className="cn-alert">
          {error}
        </span>
      )}
      {children}
    </header>
  );
}
