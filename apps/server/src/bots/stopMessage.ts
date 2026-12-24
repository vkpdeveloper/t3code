/** "Stop", "stop it" and "cancel" in each language the apps speak. */
const STOP_MESSAGES: ReadonlySet<string> = new Set([
  // English
  "stop",
  "stop it",
  "cancel",
  "cancel it",
  // German
  "stopp",
  "halt",
  "hör auf",
  "aufhören",
  "abbrechen",
  // Spanish
  "para",
  "detente",
  "detenlo",
  "cancela",
  "cancelar",
  "cancélalo",
  // French
  "arrête",
  "arrête ça",
  "arrêtez",
  "annule",
  "annuler",
  // Japanese
  "止めて",
  "やめて",
  "ストップ",
  "停止",
  "中止",
  "キャンセル",
  // Korean
  "멈춰",
  "멈춰줘",
  "그만",
  "그만해",
  "중지",
  "취소",
  // Polish
  "zatrzymaj",
  "zatrzymaj się",
  "zatrzymaj to",
  "przestań",
  "anuluj",
  // Portuguese
  "pare",
  "parar",
  "pare com isso",
  "cancele",
  // Russian
  "стоп",
  "стой",
  "остановись",
  "хватит",
  "отмена",
  "отмени",
  // Swedish
  "stoppa",
  "sluta",
  "avbryt",
  // Chinese
  "停",
  "停下",
  "停下来",
  "停下來",
  "取消",
]);

/** A message that only tells the bot to stop. Anything longer, or a question, is for the bot. */
export const isStopMessage = (text: string): boolean =>
  STOP_MESSAGES.has(
    text
      .normalize("NFC")
      .trim()
      .toLowerCase()
      .replace(/^¡/u, "")
      .replace(/[\s.!…。\uff01]+$/u, "")
      .replaceAll(/\s+/gu, " "),
  );
