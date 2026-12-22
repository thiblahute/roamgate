import type { WorkAskWords } from "./components/WorkBoard";

/**
 * The Companion window's words, in the language it writes in
 * (voice.json `companion_agent.language`, set under Preferences >
 * Companion). French and English are written out; any other fixed
 * language, and "follow", read in English until it is written here too.
 */

export type CompanionLabels = {
  all: string;
  tasks: string;
  make: string;
  chat: string;
  boards: string;
  routines: string;
  tabAll: string;
  tabSuggested: string;
  tabScheduled: string;
  search: string;
  addTask: string;
  addTaskSent: string;
  important: string;
  inProgress: string;
  ready: string;
  todo: string;
  suggested: string;
  doneRecently: string;
  nothing: string;
  nothingFound: string;
  start: string;
  started: string;
  choose: string;
  readyForReview: string;
  paused: string;
  working: string;
  waitsForYou: string;
  noticed: string;
  of: string;
  back: string;
  plan: string;
  report: string;
  approve: string;
  refuse: string;
  send: string;
  edit: string;
  dontSend: string;
  /** An item's Done button. */
  itemDone: string;
  /** Closes it as nothing to do; its owner is told `ignored`. */
  ignore: string;
  ignored: string;
  /** The button that opens the item on its Work board. */
  openOnBoard: string;
  /** An item's comment box, for its owner. */
  comment: string;
  commentSent: string;
  reopen: string;
  steer: string;
  steerSent: string;
  done: string;
  notDone: string;
  unreachable: string;
  gone: string;
  retry: string;
  pause: string;
  resume: string;
  runNow: string;
  history: string;
  morningBrief: string;
  lookAround: string;
  everyDayAt: (time: string) => string;
  everyHour: string;
  everyHours: (hours: number) => string;
  everyMinutes: (minutes: number) => string;
  off: string;
  last: (when: string) => string;
  nothingNew: string;
  startedRun: string;
  ago: (age: string) => string;
  noBoards: string;
  pickOne: string;
  /** The source's name, for a row's icon. */
  source: Record<string, string>;
  /** A board item's question card. */
  ask: WorkAskWords;
};

const FR: CompanionLabels = {
  all: "Tout",
  tasks: "Tâches",
  make: "Créations",
  chat: "Discussion",
  boards: "Tableaux",
  routines: "Routines",
  tabAll: "Tout",
  tabSuggested: "Suggérées",
  tabScheduled: "Programmées",
  search: "Chercher",
  addTask: "Ajoute une tâche, {name} s'y met",
  addTaskSent: "Envoyé : {name} s'y met.",
  important: "Important",
  inProgress: "En cours",
  ready: "Prêt à relire",
  todo: "À faire",
  suggested: "Suggérées",
  doneRecently: "Fait récemment",
  nothing: "Rien ne t'attend.",
  nothingFound: "Rien ne correspond.",
  start: "Commencer",
  started: "Lancé : {name} s'y met.",
  choose: "Choisir",
  readyForReview: "Prêt à relire",
  paused: "En pause",
  working: "En cours",
  waitsForYou: "Attend ton accord",
  noticed: "Repéré {when}",
  of: "{at} sur {count}",
  back: "Tâches",
  plan: "Ce que {name} fait",
  report: "Ce qui en est sorti",
  approve: "Approuver",
  refuse: "Refuser",
  send: "Envoyer",
  edit: "Modifier",
  dontSend: "Ne pas envoyer",
  itemDone: "Fait",
  ignore: "Ignorer",
  ignored: "Ignoré : rien à faire.",
  openOnBoard: "Ouvrir dans le tableau {project}",
  comment: "Un mot pour {owner} sur cette tâche",
  commentSent: "Envoyé à {owner}.",
  reopen: "Rouvrir",
  steer: "Dis à {name} quoi faire pour ça",
  steerSent: "Envoyé à {name} : sa réponse vient dans la discussion.",
  done: "C'est fait.",
  notDone: "Pas fait.",
  unreachable: "Roamgate est injoignable.",
  gone: "Ça n'attend plus : répondu ailleurs, ou oublié.",
  retry: "Roamgate ne l'a pas pris : réessaie.",
  pause: "Mettre en pause",
  resume: "Reprendre",
  runNow: "Lancer maintenant",
  history: "Historique",
  morningBrief: "Brief du matin",
  lookAround: "Tour d'horizon",
  everyDayAt: (time) => `Tous les jours à ${time}`,
  everyHour: "Toutes les heures, hors heures calmes",
  everyHours: (hours) => `Toutes les ${hours} heures, hors heures calmes`,
  everyMinutes: (minutes) =>
    `Toutes les ${minutes} minutes, hors heures calmes`,
  off: "Désactivé dans Préférences > Companion",
  last: (when) => `dernier ${when}`,
  nothingNew: "Rien de neuf",
  startedRun: "Lancé : il arrive dans la liste.",
  ago: (age) => age,
  noBoards: "Aucun tableau suivi.",
  pickOne: "Choisis une tâche à gauche.",
  source: {
    mail: "Courriel",
    messages: "Message",
    school: "École",
    calendar: "Agenda",
    board: "Tableau",
    web: "Web",
    files: "Fichier",
    suggested: "Suggestion",
    other: "Autre",
  },
  ask: {
    forYou: "Pour toi : ",
    toVerify: "À vérifier : ",
    other: "Autre chose…",
    reply: "Répondre",
    placeholder: "Ta réponse, avec tes mots…",
  },
};

const EN: CompanionLabels = {
  all: "Everything",
  tasks: "Tasks",
  make: "Make",
  chat: "Chat",
  boards: "Boards",
  routines: "Routines",
  tabAll: "All",
  tabSuggested: "Suggested",
  tabScheduled: "Scheduled",
  search: "Search",
  addTask: "Add a task and {name} starts on it",
  addTaskSent: "Sent: {name} starts on it.",
  important: "Important",
  inProgress: "In progress",
  ready: "Ready for review",
  todo: "To do",
  suggested: "Suggested",
  doneRecently: "Done recently",
  nothing: "Nothing waits for you.",
  nothingFound: "Nothing matches.",
  start: "Start",
  started: "Started: {name} is on it.",
  choose: "Choose",
  readyForReview: "Ready for review",
  paused: "Paused",
  working: "Working",
  waitsForYou: "Waits for your OK",
  noticed: "Noticed {when}",
  of: "{at} of {count}",
  back: "Tasks",
  plan: "What {name} does",
  report: "What came of it",
  approve: "Approve",
  refuse: "Refuse",
  send: "Send",
  edit: "Edit",
  dontSend: "Don't send",
  itemDone: "Done",
  ignore: "Ignore",
  ignored: "Ignored: nothing to do.",
  openOnBoard: "Open on the {project} board",
  comment: "A word to {owner} on this task",
  commentSent: "Sent to {owner}.",
  reopen: "Reopen",
  steer: "Tell {name} what to do about this",
  steerSent: "Sent to {name}: its answer comes in the chat.",
  done: "Done.",
  notDone: "Not done.",
  unreachable: "Roamgate could not be reached.",
  gone: "It no longer waits: answered elsewhere, or forgotten.",
  retry: "Roamgate did not take it: try again.",
  pause: "Pause",
  resume: "Resume",
  runNow: "Run now",
  history: "History",
  morningBrief: "Morning brief",
  lookAround: "Look around",
  everyDayAt: (time) => `Every day at ${time}`,
  everyHour: "Every hour, outside quiet hours",
  everyHours: (hours) => `Every ${hours} hours, outside quiet hours`,
  everyMinutes: (minutes) => `Every ${minutes} minutes, outside quiet hours`,
  off: "Off in Preferences > Companion",
  last: (when) => `last ${when}`,
  nothingNew: "Nothing new",
  startedRun: "Started: it comes in the list.",
  ago: (age) => age,
  noBoards: "No board followed.",
  pickOne: "Pick a task on the left.",
  source: {
    mail: "Mail",
    messages: "Message",
    school: "School",
    calendar: "Calendar",
    board: "Board",
    web: "Web",
    files: "File",
    suggested: "Suggestion",
    other: "Other",
  },
  ask: {
    forYou: "For you: ",
    toVerify: "To verify: ",
    other: "Something else",
    reply: "Reply",
    placeholder: "Your answer, in your own words...",
  },
};

/** The window's words for `companion_agent.language` ("follow" or a name). */
export function companionLabels(language: string | undefined): CompanionLabels {
  return language?.trim().toLowerCase() === "french" ? FR : EN;
}

/** `template` with `{key}` replaced by `values[key]`. */
export function fill(
  template: string,
  values: Record<string, string | number>,
): string {
  return template.replace(/\{(\w+)\}/g, (all, key: string) =>
    key in values ? String(values[key]) : all,
  );
}

/** A short age: 3 h, 2 j / 2 d, 5 min. */
export function shortAge(
  at: number,
  now: number,
  language: string | undefined,
): string {
  const minutes = Math.max(0, Math.round((now - at) / 60_000));
  const french = companionLabels(language) === FR;
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} h`;
  const days = Math.round(hours / 24);
  if (days < 7) return french ? `${days} j` : `${days} d`;
  const weeks = Math.round(days / 7);
  return french ? `${weeks} sem` : `${weeks} w`;
}
