import type {
  StoreHealth,
} from "../types";
import { invoke } from "@tauri-apps/api/core";
import { desktop } from "./runtime";

/** Load-time health of the local todo and meeting JSON files. Browser previews
 *  have no on-disk store, so they report a healthy empty list. */
export async function getStoreHealth(): Promise<StoreHealth[]> {
  if (!desktop) return [];
  return invoke<StoreHealth[]>("get_store_health");
}
