// The one icon wrapper (ADR-0380): Phosphor, Light weight for tools and Duotone for agent things.
// Components use `Icon`, never the package; each glyph is imported on its own to keep the bundle small.
import { ArrowClockwiseIcon } from "@phosphor-icons/react/dist/csr/ArrowClockwise";
import { ArrowCounterClockwiseIcon } from "@phosphor-icons/react/dist/csr/ArrowCounterClockwise";
import { PersonSimpleIcon } from "@phosphor-icons/react/dist/csr/PersonSimple";
import { ShuffleSimpleIcon } from "@phosphor-icons/react/dist/csr/ShuffleSimple";
import { XCircleIcon } from "@phosphor-icons/react/dist/csr/XCircle";
import { ChatCircleIcon } from "@phosphor-icons/react/dist/csr/ChatCircle";
import { CheckIcon } from "@phosphor-icons/react/dist/csr/Check";
import { CheckCircleIcon } from "@phosphor-icons/react/dist/csr/CheckCircle";
import { CubeIcon } from "@phosphor-icons/react/dist/csr/Cube";
import { EyeIcon } from "@phosphor-icons/react/dist/csr/Eye";
import { FolderIcon } from "@phosphor-icons/react/dist/csr/Folder";
import { GearIcon } from "@phosphor-icons/react/dist/csr/Gear";
import { GraphIcon } from "@phosphor-icons/react/dist/csr/Graph";
import { KanbanIcon } from "@phosphor-icons/react/dist/csr/Kanban";
import { MagnifyingGlassIcon } from "@phosphor-icons/react/dist/csr/MagnifyingGlass";
import { PaletteIcon } from "@phosphor-icons/react/dist/csr/Palette";
import { PauseIcon } from "@phosphor-icons/react/dist/csr/Pause";
import { PlayIcon } from "@phosphor-icons/react/dist/csr/Play";
import { PlusIcon } from "@phosphor-icons/react/dist/csr/Plus";
import { SparkleIcon } from "@phosphor-icons/react/dist/csr/Sparkle";
import { StackIcon } from "@phosphor-icons/react/dist/csr/Stack";
import { StopIcon } from "@phosphor-icons/react/dist/csr/Stop";
import { PackageIcon } from "@phosphor-icons/react/dist/csr/Package";
import { ImageIcon } from "@phosphor-icons/react/dist/csr/Image";
import { SwatchesIcon } from "@phosphor-icons/react/dist/csr/Swatches";
import { FileIcon } from "@phosphor-icons/react/dist/csr/File";
import { DotsSixVerticalIcon } from "@phosphor-icons/react/dist/csr/DotsSixVertical";
import { FileCodeIcon } from "@phosphor-icons/react/dist/csr/FileCode";
import { CaretRightIcon } from "@phosphor-icons/react/dist/csr/CaretRight";
import { CaretDownIcon } from "@phosphor-icons/react/dist/csr/CaretDown";
import { CursorIcon } from "@phosphor-icons/react/dist/csr/Cursor";
import { ArrowsOutCardinalIcon } from "@phosphor-icons/react/dist/csr/ArrowsOutCardinal";
import { ArrowsClockwiseIcon } from "@phosphor-icons/react/dist/csr/ArrowsClockwise";
import { CornersOutIcon } from "@phosphor-icons/react/dist/csr/CornersOut";
import { BoneIcon } from "@phosphor-icons/react/dist/csr/Bone";
import { ArrowSquareOutIcon } from "@phosphor-icons/react/dist/csr/ArrowSquareOut";
import { SkipForwardIcon } from "@phosphor-icons/react/dist/csr/SkipForward";
import { SunIcon } from "@phosphor-icons/react/dist/csr/Sun";
import { WarningIcon } from "@phosphor-icons/react/dist/csr/Warning";
import { NetworkIcon } from "@phosphor-icons/react/dist/csr/Network";
import { XIcon } from "@phosphor-icons/react/dist/csr/X";
import { CaretLeftIcon } from "@phosphor-icons/react/dist/csr/CaretLeft";
import { CopyIcon } from "@phosphor-icons/react/dist/csr/Copy";
import { FilmStripIcon } from "@phosphor-icons/react/dist/csr/FilmStrip";
import { KeyIcon } from "@phosphor-icons/react/dist/csr/Key";
import { RecordIcon } from "@phosphor-icons/react/dist/csr/Record";
import { RepeatIcon } from "@phosphor-icons/react/dist/csr/Repeat";
import { SkipBackIcon } from "@phosphor-icons/react/dist/csr/SkipBack";

import type { KindName } from "../theme/tokens";

const GLYPHS = {
  add: PlusIcon,
  agent: SparkleIcon,
  anim: FilmStripIcon,
  approve: CheckIcon,
  blend: ShuffleSimpleIcon,
  board: KanbanIcon,
  caretDown: CaretDownIcon,
  caretRight: CaretRightIcon,
  close: XIcon,
  compiled: CheckCircleIcon,
  compileError: XCircleIcon,
  code: FileCodeIcon,
  copy: CopyIcon,
  grip: DotsSixVerticalIcon,
  entity: CubeIcon,
  file: FileIcon,
  folder: FolderIcon,
  graph: GraphIcon,
  image: ImageIcon,
  inspect: MagnifyingGlassIcon,
  key: KeyIcon,
  light: SunIcon,
  loop: RepeatIcon,
  lut: SwatchesIcon,
  material: PaletteIcon,
  move: ArrowsOutCardinalIcon,
  network: NetworkIcon,
  pause: PauseIcon,
  person: PersonSimpleIcon,
  play: PlayIcon,
  popout: ArrowSquareOutIcon,
  prefab: PackageIcon,
  question: ChatCircleIcon,
  record: RecordIcon,
  redo: ArrowClockwiseIcon,
  rig: BoneIcon,
  rotate: ArrowsClockwiseIcon,
  scale: CornersOutIcon,
  scene: StackIcon,
  select: CursorIcon,
  settings: GearIcon,
  step: SkipForwardIcon,
  stepBack: CaretLeftIcon,
  stop: StopIcon,
  toEnd: SkipForwardIcon,
  toFront: SkipBackIcon,
  undo: ArrowCounterClockwiseIcon,
  view: EyeIcon,
  warning: WarningIcon,
} as const;

/** An icon's name in the editor's set. */
export type IconName = keyof typeof GLYPHS;

/** Every icon name, for pickers and tests. */
export const ICON_NAMES = Object.keys(GLYPHS) as IconName[];

interface Props {
  name: IconName;
  /** Drawn for something an agent made, owns or is doing: the Duotone weight. */
  agent?: boolean;
  /** Size in px (16 by default). */
  size?: number;
  /** Makes the icon an image with this name; without it the icon is decorative. */
  label?: string;
  /** Tints the icon with its kind's colour (files, entities); otherwise it takes the text colour. */
  kind?: KindName;
}

/** One icon in the current colour. */
export function Icon({ name, agent = false, size = 16, label, kind }: Props) {
  const Glyph = GLYPHS[name];
  if (Glyph === undefined) return null;
  const a11y = label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label };
  const tint = kind === undefined ? {} : { "data-kind": kind, style: { color: `var(--k-${kind})` } };
  // Tinted icons draw a heavier line, so their colour reads at row size.
  const weight = agent ? "duotone" : kind === undefined ? "light" : "regular";
  return <Glyph size={size} weight={weight} data-icon={name} {...tint} {...a11y} />;
}
