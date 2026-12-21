import { Canvas, Path2D } from "nsh";
import { colors } from "./theme";

// One 24-point stroke grid, rendered by NSH, including the compact tree glyphs.
const shapes = {
  branch: "M6 3v12 M6 14C6 10 18 14 18 7 M6 15a3 3 0 1 0 .01 6A3 3 0 1 0 6 15 M18 2a3 3 0 1 0 .01 6A3 3 0 1 0 18 2",
  history: "M3 10a9 9 0 1 1 1 7 M3 4v6h6 M12 7v5l4 2",
  alert: "M12 3L2 21h20z M12 9v5 M12 17v.3",
  book: "M12 6C9 4 5 4 2 5v14c3-1 7-1 10 1 3-2 7-2 10-1V5c-3-1-7-1-10 1v14",
  prompt: "M5 5l7 7-7 7 M13 19h6",
  broom: "M13 10l7-7 M11 8l5 5-6 7H3v-6z M7 16l-3 3",
  terminal: "M3 4h18v16H3z M6 9l3 3-3 3 M12 15h5",
  server: "M3 3.5h18V10H3z M3 14h18v6.5H3z M6 6.8h1 M6 17.2h1",
  folder: "M2.5 5h7l2.5 3h9.5v11.5h-19z",
  monitor: "M3 17l6-6 4 4 7-8 M16 7h4v4 M4 5v4 M2 7h4",
  network:
    "M12 2a2.5 2.5 0 1 0 .01 5A2.5 2.5 0 0 0 12 2 M4 10a2 2 0 1 0 .01 4A2 2 0 0 0 4 10 M20 10a2 2 0 1 0 .01 4A2 2 0 0 0 20 10 M12 17a2.5 2.5 0 1 0 .01 5A2.5 2.5 0 0 0 12 17 M6 12h12 M12 7v10 M10 10h4v4h-4z",
  settings:
    "M10 2h4l.6 2.5 2.4 1.4 2.5-.8 2 3.5-2 1.7v3.4l2 1.7-2 3.5-2.5-.8-2.4 1.4L14 22h-4l-.6-2.5L7 18.1l-2.5.8-2-3.5 2-1.7v-3.4l-2-1.7 2-3.5 2.5.8 2.4-1.4z M15.5 12a3.5 3.5 0 1 1-7 0 3.5 3.5 0 1 1 7 0",
  key: "M10 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0 M10 12h12m-3 0v4m-4-4v3",
  phone: "M7 2.5h10v19H7z M11 18.5h2",
  laptop: "M4 5h16v12H4z M2 19h20",
  search: "M16.5 10a6.5 6.5 0 1 1-13 0 6.5 6.5 0 1 1 13 0 M15 15l5.5 5.5",
  sun:
    "M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0 M12 2v2 M12 20v2 M2 12h2 M20 12h2 M5 5l1.5 1.5 M17.5 17.5L19 19 M5 19l1.5-1.5 M17.5 6.5L19 5",
  moon: "M21 14A9.5 9.5 0 0 1 10 3a9.5 9.5 0 1 0 11 11Z",
  plus: "M5 12h14 M12 5v14",
  close: "M6 6l12 12 M18 6L6 18",
  right: "M9 6l6 6-6 6",
  down: "M6 9l6 6 6-6",
  up: "M6 15l6-6 6 6",
  more: "M4 12h.4 M11.8 12h.4 M19.6 12h.4",
  edit: "M4 16l12-12 4 4-12 12H4z M13 7l4 4",
  trash: "M4 6h16 M9 6V3h6v3 M6 6l1 15h10l1-15 M10 10v7 M14 10v7",
  bolt: "M13 2L5 14h6l-1 8 9-13h-7z",
  file: "M5 2.5h9l5 5v14H5z M14 3v5h5 M8.5 12h7 M8.5 16h5",
  copy: "M8 3h12v14H8z M5 7H3v14h12v-1",
  cable: "M3 14h4v5H3z M17 5h4v5h-4z M5 14V7a3.5 3.5 0 0 1 7 0v10a3.5 3.5 0 0 0 7 0v-7",
  play: "M7 4l12 8-12 8z",
  stop: "M6 6h12v12H6z",
  check: "M4 12l5 5L20 6",
  reboot: "M20 4v6h-6 M20 10a8 8 0 1 0-.8 7",
  power: "M12 3v9 M7 6a8 8 0 1 0 10 0",
  arrow: "M4 12h15m-6-6 6 6-6 6",
  enter: "M20 5v10H4m5-5-5 5 5 5",
  upload: "M12 17V3m-6 6 6-6 6 6 M4 16v5h16v-5",
  download: "M12 3v14m-6-6 6 6 6-6 M4 16v5h16v-5",
  lock: "M5 10h14v11H5z M8 10V7a4 4 0 0 1 8 0v3 M12 14v3",
  panel: "M3 4h18v16H3z M9 4v16",
};
export type Glyph = keyof typeof shapes;
export function Icon(p: { name: Glyph; size?: number; color?: string }) {
  return (
    <Canvas
      style={{ width: p.size ?? 16, height: p.size ?? 16, flexShrink: 0 }}
      draw={(ctx, size) => {
        ctx.scale(size.width / 24, size.height / 24);
        ctx.lineCap = "round";
        ctx.lineJoin = "round";
        ctx.lineWidth = p.name === "more" ? 3.6 : size.width < 16 ? 2.25 : 2;
        ctx.strokeStyle = p.color || colors().text;
        ctx.stroke(new Path2D(shapes[p.name]));
      }}
    />
  );
}
