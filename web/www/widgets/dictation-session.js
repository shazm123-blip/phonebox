// Shared Android speech-recognition sessions. Dictation and Home Assistant voice use the exact same bridge events.
export const dictationSessions = new Map();

export const dictationErrors = {
  '1': 'w.dictate.network', '2': 'w.dictate.network', '4': 'w.dictate.network', '13': 'w.dictate.network',
  '6': 'w.dictate.noMatch', '7': 'w.dictate.noMatch',
  '9': 'w.dictate.permission', permission: 'w.dictate.permission', 'permission-blocked': 'w.dictate.permissionBlocked',
  unavailable: 'w.dictate.unavailable', 'offline-unsupported': 'w.dictate.offlineUnsupported', 'offline-unavailable': 'w.dictate.network',
};

window.onAndroidSpeech = (kind, text, id) => {
  const handler = dictationSessions.get(id);
  if (handler) handler(kind, text, id);
};
