// AVIF files are decoded here, by WebView2, because there is no pure-Rust AVIF decoder yet. The
// pixels go back to Rust as a PNG in the app's temp folder and are converted from there.
import { stemOf } from "./format";
import { readAvif, stageBytes } from "./ipc";

export async function decodeAvifToPng(path: string): Promise<string> {
  const bytes = await readAvif(path);
  const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/avif" }));
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("canvas");
  ctx.drawImage(bitmap, 0, 0);
  bitmap.close();
  const png = await canvas.convertToBlob({ type: "image/png" });
  return stageBytes(new Uint8Array(await png.arrayBuffer()), `${stemOf(path)}.png`);
}
