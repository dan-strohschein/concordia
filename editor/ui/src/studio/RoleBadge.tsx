// An actor, with its role's color when it is an agent (the generated agent's color, ADR-0083).
import { Badge } from "../ui/Badge";
import { agentRole } from "./studio";

export function RoleBadge({ actor, color }: { actor: string; color: string | undefined }) {
  const role = agentRole(actor);
  if (role === undefined) return <span className="cn-actor">{actor}</span>;
  return (
    <Badge colour={color} label={`role ${role}`} title={role}>
      {actor}
    </Badge>
  );
}
