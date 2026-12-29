import { Repeat } from "lucide-react";
import type { MeetingKind } from "./meetings";

export function KindIcon({ kind }: { kind: MeetingKind }) {
  return kind === "recurring" ? (
    <Repeat size={10} aria-hidden="true" />
  ) : (
    <i className="meeting-kind-dot" aria-hidden="true" />
  );
}
