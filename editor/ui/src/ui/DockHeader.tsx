// A dock's title row: icon, name, then anything the dock adds (badges, buttons).
import { Icon, type IconName } from "../icons/Icon";
import "./styles";

/** The header at the top of a dock. */
export function DockHeader({ title, icon, children }: { title: string; icon?: IconName; children?: React.ReactNode }) {
  return (
    <header className="cn-dock-header">
      {icon !== undefined && <Icon name={icon} />}
      <h2>{title}</h2>
      {children}
    </header>
  );
}
