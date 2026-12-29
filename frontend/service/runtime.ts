import { isTauri } from "@tauri-apps/api/core";
import type { TodoItem } from "../types";

export const desktop = isTauri();
const demoParam = () =>
  typeof location !== "undefined" &&
  new URLSearchParams(location.search).get("demo") === "1";
export const initialDemo = !desktop && demoParam();
/** Opt-in browser fixtures: ?demo=1 (the full demo mode), the older
 *  ?todos-demo=1 switch, or the todos-demo localStorage flag. Desktop is
 *  untouched. */
export const searchFlag = (name: string) =>
  typeof location !== "undefined" &&
  new URLSearchParams(location.search).get(name) === "1";
export const todosDemoNow = () =>
  !desktop &&
  (searchFlag("demo") ||
    searchFlag("todos-demo") ||
    (typeof window !== "undefined" &&
      window.localStorage.getItem("todos-demo") === "1"));
// Debug/inspection hook: set window.__TODO_FIXTURE__ before the app loads to
// supply exact items for visual verification. Never read in desktop mode.
declare global {
  interface Window {
    __TODO_FIXTURE__?: TodoItem[];
  }
}
// Live binding so the app's demo toggle can switch the todo/meeting fixture
// gate without a page reload. Every service call re-reads the URL itself.
export let todosDemo = todosDemoNow();
export function syncTodosDemoMode(): boolean {
  todosDemo = todosDemoNow();
  return todosDemo;
}
