/** Gives the browser a text to save as a file. */
export function save(text, type, name) {
  const link = document.createElement('a');
  link.href = URL.createObjectURL(new Blob([text], { type }));
  link.download = name.replace(/[^\p{L}\p{N}_.-]+/gu, '-');
  link.click();
  URL.revokeObjectURL(link.href);
}
