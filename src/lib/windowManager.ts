/// Window Manager: posiciona e redimensiona a janela do Aether com hotkeys.
/// Usa a Tauri Window API para mover e redimensionar.

import { getCurrentWindow, currentMonitor, LogicalPosition, LogicalSize } from "@tauri-apps/api/window";

export type TilePos = "left" | "right" | "top" | "bottom" | "maximize" | "restore" | "center" | "topLeft" | "topRight" | "bottomLeft" | "bottomRight";

async function getMonitorSize() {
  const monitor = await currentMonitor();
  if (!monitor) return { width: 1920, height: 1080 };
  const logical = monitor.size.toLogical(monitor.scaleFactor);
  return { width: logical.width, height: logical.height };
}

export async function tileWindow(pos: TilePos) {
  const win = getCurrentWindow();
  const { width: sw, height: sh } = await getMonitorSize();
  const w = Math.floor(sw / 2);
  const h = Math.floor(sh / 2);

  await win.setAlwaysOnTop(false);

  switch (pos) {
    case "left":
      await win.setPosition(new LogicalPosition(0, 0));
      await win.setSize(new LogicalSize(w, sh));
      break;
    case "right":
      await win.setPosition(new LogicalPosition(w, 0));
      await win.setSize(new LogicalSize(sw - w, sh));
      break;
    case "top":
      await win.setPosition(new LogicalPosition(0, 0));
      await win.setSize(new LogicalSize(sw, h));
      break;
    case "bottom":
      await win.setPosition(new LogicalPosition(0, h));
      await win.setSize(new LogicalSize(sw, sh - h));
      break;
    case "topLeft":
      await win.setPosition(new LogicalPosition(0, 0));
      await win.setSize(new LogicalSize(w, h));
      break;
    case "topRight":
      await win.setPosition(new LogicalPosition(w, 0));
      await win.setSize(new LogicalSize(sw - w, h));
      break;
    case "bottomLeft":
      await win.setPosition(new LogicalPosition(0, h));
      await win.setSize(new LogicalSize(w, sh - h));
      break;
    case "bottomRight":
      await win.setPosition(new LogicalPosition(w, h));
      await win.setSize(new LogicalSize(sw - w, sh - h));
      break;
    case "maximize":
      await win.maximize();
      break;
    case "restore":
      await win.unmaximize();
      await win.setSize(new LogicalSize(1280, 800));
      await win.center();
      break;
    case "center":
      await win.setSize(new LogicalSize(1280, 800));
      await win.center();
      break;
  }
}
