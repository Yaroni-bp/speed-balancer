// chrome.i18n follows the browser's UI language (not the app's language setting), default_locale "en".

export function t(key: string, name?: string): string {
  return name === undefined ? chrome.i18n.getMessage(key) : chrome.i18n.getMessage(key, [name]);
}

export function uiLanguage(): string {
  return chrome.i18n.getUILanguage();
}
