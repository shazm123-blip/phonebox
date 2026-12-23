// What the AI is doing right now, for the Pet widget: reading, searching, working, testing, thinking, or a
// test result / failed tool for a few seconds. Claude Code tells it through its hooks: the agent puts the activity on
// that session's row (its "activity" field, AiActivity.cs) and decides how long a result lasts, so the phone's clock
// never comes into it. Codex, Antigravity and the rest are read from the last tool their session used.
// Pure functions, no DOM.

const BUSY = new Set(['busy', 'shell']);
export const RESULTS = new Set(['tests_ok', 'tests_fail', 'error']);
/** How long a result shows (as AiActivity.ResultMs on the agent). */
export const RESULT_MS = 4000;
const KNOWN = new Set(['thinking', 'reading', 'searching', 'working', 'testing', ...RESULTS]);

// tool names as Claude Code, Codex, Antigravity, Cursor and Gemini write them, lower case
const READING = new Set(['read', 'glob', 'grep', 'ls', 'notebookread', 'read_file', 'view_file', 'view_image',
  'list_dir', 'list_directory', 'grep_search', 'find_by_name', 'codebase_search', 'search_files', 'read_many_files',
  'view_file_outline', 'view_code_item', 'read_terminal']);
const SEARCHING = new Set(['websearch', 'webfetch', 'web_search', 'search_web', 'web_fetch', 'read_url_content',
  'fetch', 'google_web_search', 'browser_subagent']);
const THINKING = new Set(['update_plan', 'update_steps', 'todowrite', 'todo_write', 'send_message', 'task_boundary',
  'notify_user', 'exitplanmode']);

/** The activity a tool name stands for: reading, searching, thinking, or working (anything that changes things). */
export function toolActivity(name) {
  const n = typeof name === 'string' ? name.toLowerCase() : '';
  if (!n) return 'thinking';
  if (READING.has(n)) return 'reading';
  if (SEARCHING.has(n)) return 'searching';
  if (THINKING.has(n)) return 'thinking';
  return 'working';
}

/**
 * What the AI is doing: { act, tool } or null when nothing works. [sessions]: the agent's session list (status, tool,
 * activity, lastTool, since).
 */
export function aiActivity(sessions, results = true) {
  const all = Array.isArray(sessions) ? sessions.filter(Boolean) : [];
  // a result shows for its moment even when the turn ended right after it (unless [results] is false)
  const result = results && all.find((s) => RESULTS.has(s.activity));
  if (result) return { act: result.activity, tool: result.tool || '', id: result.id, mark: result.activityId ?? null };
  // otherwise the busy session that moved last: its hook's activity, or else its last tool
  const busy = all.filter((s) => BUSY.has(s.status)).sort((a, b) => (b.since || 0) - (a.since || 0));
  if (!busy.length) return null;
  const s = busy[0];
  const act = KNOWN.has(s.activity) && (results || !RESULTS.has(s.activity)) ? s.activity : s.lastTool ? toolActivity(s.lastTool) : 'thinking';
  return { act, tool: s.tool || '', id: s.id };
}
