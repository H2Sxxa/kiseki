export function has_gpu_api() {
  return !!navigator.gpu;
}

/** @param {string} name @param {string} content */
export function download_text(name, content) {
  const link = document.createElement("a");
  link.download = name;
  link.href = URL.createObjectURL(new Blob([content], { type: "text/plain;charset=utf-8" }));
  try {
    link.click();
  } finally {
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  }
}
