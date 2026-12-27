"use strict";
// Line icons on a 20 by 20 grid.
const ICONS = {
  app: "M3 4h14v12H3zM3 7.5h14M5.5 5.8h.01",
  bin: "M3 5h14M8 5V3h4v2M5 5l1 12h8l1-12M8.5 8.5v5M11.5 8.5v5",
  case: "M3 6.500h14v10H3zM7.500 6.500V4h5v2.500M3 11h14",
  chat: "M3 4h14v10H9l-4 3.5V14H3zM7 9h.01M10 9h.01M13 9h.01",
  clock: "M10 2.500a7.500 7.500 0 1 0 0 15 7.500 7.500 0 0 0 0-15ZM10 6v4.300l2.800 1.700",
  close: "M5 5l10 10M15 5 5 15",
  cloud: "M6 15.5a3.7 3.7 0 0 1-.5-7.300 4.600 4.600 0 0 1 9-.5 3.900 3.900 0 0 1-.5 7.800z",
  code: "M7 6l-4 4 4 4M13 6l4 4-4 4",
  copies: "M7 7h10v10H7zM13 7V3H3v10h4",
  doc: "M5 2.500h7l3 3v12H5zM12 2.500v3h3M7.500 10h5M7.500 13h5",
  down: "M10 3v9M6.500 8.500 10 12l3.500-3.500M3 16.500h14",
  drive: "M3 11h14v5H3zM3 11l2-7h10l2 7M14 13.500h.01",
  film: "M3 4h14v12H3zM7 4v12M13 4v12M3 8h4M3 12h4M13 8h4M13 12h4",
  folder: "M2.500 4.500h5l2 2h8v9.500h-15z",
  game: "M6 6.500h8c2.500 0 4 2.300 4 5 0 3-2.400 3.800-4 1.700L12.900 12H7.100L6 13.200C4.400 15.300 2 14.500 2 11.500c0-2.700 1.500-5 4-5ZM6.500 8.300v2.400M5.300 9.500h2.400M13.300 8.800h.01M14.700 10.200h.01",
  grow: "M3 16.500h14M4.500 13.500l4-4 3 2.500 5-6M12.500 5.500h4.200v4.200",
  layers: "M10 3l7 3.500-7 3.500-7-3.500zM3 10l7 3.500 7-3.500M3 13.500 10 17l7-3.500",
  mail: "M2.500 4.500h15v11h-15zM2.500 5l7.500 6 7.500-6",
  memory: "M5 5h10v10H5zM8 8h4v4H8zM8 2.500V5M12 2.500V5M8 15v2.500M12 15v2.500M2.500 8H5M2.500 12H5M15 8h2.500M15 12h2.500",
  move: "M2.500 6h7l0 9h-7zM12.500 10.500h5M15 8l2.500 2.500L15 13",
  music: "M7 15V5l9-2v10M7 15a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM16 13a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z",
  phone: "M6 2.500h8v15H6zM9 15h2",
  photo: "M3 4h14v12H3zM3 13.500l4-4 4 4 2.500-2.500 3.500 3.500M13 7.500h.01",
  pin: "M7 3h6l-1 5 2.500 3h-9L8 8zM10 11v6",
  school: "M10 4 2.500 7.800 10 11.600l7.500-3.800zM5.500 9.500V14c2.500 1.900 6.500 1.900 9 0V9.500M17.500 7.800v4.700",
  search: "M8.500 3a5.500 5.500 0 1 0 0 11 5.500 5.500 0 0 0 0-11ZM12.500 12.500 17 17",
  settings: "M3 6h8M15 6h2M3 14h2M9 14h8M13 4v4M7 12v4",
  shield: "M10 2.500l6 2.200v4.800c0 4-2.600 6.600-6 8-3.400-1.400-6-4-6-8V4.700z",
  squeeze: "M10 2v5M7.500 4.800 10 7.300l2.500-2.500M10 18v-5M7.500 15.200 10 12.700l2.500 2.500M3 10h14",
  system: "M3 3h6v6H3zM11 3h6v6h-6zM3 11h6v6H3zM11 11h6v6h-6z",
  temp: "M5 3h10M5 17h10M6 3v3l4 4 4-4V3M6 17v-3l4-4 4 4v3",
  web: "M10 2.500a7.500 7.500 0 1 0 0 15 7.500 7.500 0 0 0 0-15ZM2.500 10h15M10 2.500c4.500 5 4.500 10 0 15M10 2.500c-4.500 5-4.500 10 0 15",
};

function icon(name) {
  const space = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(space, "svg");
  svg.setAttribute("viewBox", "0 0 20 20");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(space, "path");
  path.setAttribute("d", Object.hasOwn(ICONS, name) ? ICONS[name] : ICONS.folder);
  svg.append(path);
  return svg;
}
