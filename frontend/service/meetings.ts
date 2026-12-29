import { invoke } from "@tauri-apps/api/core";
import type { MeetingInput, MeetingItem } from "../types";
import { desktop, todosDemoNow } from "./runtime";
import {
  demoCreateMeeting,
  demoDeleteMeeting,
  demoListMeetings,
  demoUpdateMeeting,
} from "./demo/meetings";

export async function listMeetings(): Promise<MeetingItem[]> {
  if (!desktop) return todosDemoNow() ? demoListMeetings() : [];
  return invoke<MeetingItem[]>("list_meetings");
}

export async function createMeeting(input: MeetingInput): Promise<MeetingItem> {
  if (todosDemoNow()) return demoCreateMeeting(input);
  if (!desktop) throw new Error("仅桌面端可保存会议");
  return invoke<MeetingItem>("create_meeting", { input });
}

export async function updateMeeting(
  id: string,
  input: MeetingInput,
): Promise<MeetingItem> {
  if (todosDemoNow()) return demoUpdateMeeting(id, input);
  if (!desktop) throw new Error("仅桌面端可保存会议");
  return invoke<MeetingItem>("update_meeting", { id, input });
}

export async function deleteMeeting(id: string): Promise<number> {
  if (todosDemoNow()) return demoDeleteMeeting(id);
  if (!desktop) throw new Error("仅桌面端可保存会议");
  return invoke<number>("delete_meeting", { id });
}
