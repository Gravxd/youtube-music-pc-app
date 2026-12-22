/**
 * Extracts a balanced, luminous dominant RGB color from a data-URL album artwork image
 * for subtle dark-theme ambient tinting.
 */
export async function extractDominantRgb(
  dataUrl: string
): Promise<[number, number, number] | null> {
  return new Promise((resolve) => {
    const img = new Image();
    img.onload = () => {
      try {
        const size = 24;
        const canvas = document.createElement("canvas");
        canvas.width = size;
        canvas.height = size;
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        if (!ctx) {
          resolve(null);
          return;
        }
        ctx.drawImage(img, 0, 0, size, size);
        const { data } = ctx.getImageData(0, 0, size, size);

        // Quantize into 16-step color buckets weighted by saturation so vivid album hues win over grays
        const buckets = new Map<
          string,
          { r: number; g: number; b: number; weight: number }
        >();

        for (let i = 0; i < data.length; i += 4) {
          const a = data[i + 3];
          if (a < 180) continue;
          const r = data[i];
          const g = data[i + 1];
          const b = data[i + 2];

          const max = Math.max(r, g, b);
          const min = Math.min(r, g, b);
          const lum = (max + min) / 510;
          if (lum < 0.08 || lum > 0.92) continue;

          const sat = max === 0 ? 0 : (max - min) / max;
          const weight = 0.25 + sat * sat * 2.5;
          const key = `${r >> 4},${g >> 4},${b >> 4}`;
          const prev = buckets.get(key);
          if (prev) {
            prev.r += r * weight;
            prev.g += g * weight;
            prev.b += b * weight;
            prev.weight += weight;
          } else {
            buckets.set(key, {
              r: r * weight,
              g: g * weight,
              b: b * weight,
              weight,
            });
          }
        }

        let best: { r: number; g: number; b: number; weight: number } | null = null;
        for (const b of buckets.values()) {
          if (!best || b.weight > best.weight) {
            best = b;
          }
        }

        if (!best || best.weight <= 0) {
          resolve(null);
          return;
        }

        let r = best.r / best.weight;
        let g = best.g / best.weight;
        let b = best.b / best.weight;

        // Keep dark-UI readability: gently lift very dark colors and cap washed-out whites
        const maxC = Math.max(r, g, b, 1);
        if (maxC < 115) {
          const boost = 115 / maxC;
          r = Math.min(240, r * boost);
          g = Math.min(240, g * boost);
          b = Math.min(240, b * boost);
        }

        resolve([Math.round(r), Math.round(g), Math.round(b)]);
      } catch {
        resolve(null);
      }
    };
    img.onerror = () => resolve(null);
    img.src = dataUrl;
  });
}
