// The downloads of the page: a file of the result, a figure as SVG and as PNG.

/** Downloads a blob as a file of the name. */
export function downloadBlob(blob, name) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(blob);
  link.download = name;
  link.click();
  // released once the browser took the download, which a release right after the click cancels
  setTimeout(() => URL.revokeObjectURL(link.href), 10000);
}

/** A name of a file of a text: its words joined by `_`, a superscript or subscript digit as its digit. */
export function fileName(...parts) {
  return parts.map((part) => String(part).normalize("NFKD").replace(/[^\w.-]+/g, "_").replace(/^_+|_+$/g, "")).join("-");
}

/**
 * The PNG of an SVG, on white, at `scale` times its pixels.
 *
 * @param {string} svg the SVG of plot.wasm
 * @param {{width: number, height: number}} size its size in pixels
 * @param {number} [scale=2] the pixels of the PNG per pixel of the SVG
 * @returns {Promise<Blob>}
 */
export async function pngOf(svg, { width, height }, scale = 2) {
  const url = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
  try {
    const image = new Image();
    image.decoding = "sync";
    await new Promise((resolve, reject) => {
      image.onload = resolve;
      image.onerror = () => reject(new Error("the SVG of the figure could not be read as an image"));
      image.src = url;
    });
    const canvas = document.createElement("canvas");
    canvas.width = Math.ceil(width * scale);
    canvas.height = Math.ceil(height * scale);
    const context = canvas.getContext("2d");
    context.fillStyle = "#ffffff";
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
    return await new Promise((resolve, reject) =>
      canvas.toBlob((blob) => (blob ? resolve(blob) : reject(new Error("the PNG could not be made"))), "image/png"),
    );
  } finally {
    URL.revokeObjectURL(url);
  }
}
