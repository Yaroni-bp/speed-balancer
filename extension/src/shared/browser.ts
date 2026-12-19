// Chromium vs Firefox by feature, not by UA: Firefox has no downloads.onDeterminingFilename (ARCHITECTURE §16.7).

type FilenameEvent = typeof chrome.downloads.onDeterminingFilename;

/** The Chromium pre-start hook; undefined in Firefox, which catches via downloads.onCreated instead. */
export function filenameEvent(): FilenameEvent | undefined {
  return (chrome.downloads as { onDeterminingFilename?: FilenameEvent }).onDeterminingFilename;
}
