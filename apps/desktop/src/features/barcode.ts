import { BinaryBitmap, HybridBinarizer, MultiFormatReader, RGBLuminanceSource } from '@zxing/library';

export function createDecoder() {
  const reader = new MultiFormatReader();
  const canvas = document.createElement('canvas');
  const context = canvas.getContext('2d', { willReadFrequently: true });
  if (!context) throw new Error('Canvas unavailable');
  return (frame: HTMLVideoElement | HTMLImageElement) => {
    const [w, h] = frame instanceof HTMLVideoElement
      ? [frame.videoWidth, frame.videoHeight] : [frame.naturalWidth, frame.naturalHeight];
    if (!w || !h) return;
    const scale = Math.min(1, 1440 / Math.max(w, h));
    const width = canvas.width = Math.max(1, Math.round(w * scale));
    const height = canvas.height = Math.max(1, Math.round(h * scale));
    context.fillStyle = '#fff';
    context.fillRect(0, 0, width, height);
    context.drawImage(frame, 0, 0, width, height);
    const pixels = context.getImageData(0, 0, width, height).data;
    const gray = new Uint8ClampedArray(width * height);
    for (let i = 0, p = 0; i < gray.length; i++, p += 4) {
      gray[i] = (pixels[p] + 2 * pixels[p + 1] + pixels[p + 2]) >> 2;
    }
    const source = new RGBLuminanceSource(gray, width, height);
    try {
      return reader.decodeWithState(new BinaryBitmap(new HybridBinarizer(source))).getText();
    } catch {
      // A live frame may not contain a complete code yet.
      return undefined;
    } finally { reader.reset(); }
  };
}
