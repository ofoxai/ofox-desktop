import { invoke } from "@tauri-apps/api/core";
import type { InstallationStatus } from "./toolUpdates";

export interface InstallInventoryEntry {
  toolId: string;
  status: InstallationStatus;
  version?: string | null;
  path?: string | null;
  error?: string | null;
  bindingProbe?: {
    status: InstallationStatus;
    version: string | null;
    error: string | null;
  };
  managedCopy?: {
    state: "managed" | "needsReview";
    version?: string | null;
    path: string;
  } | null;
}

let latestInventory:
  { rows: InstallInventoryEntry[]; checkedAt: number } | undefined;
let inventoryGeneration = 0;

export function readInstallInventorySnapshot() {
  return latestInventory;
}

export function invalidateInstallInventorySnapshot() {
  latestInventory = undefined;
  inventoryGeneration += 1;
}

/** Local probes only: no OFox keys, bindings, model snapshots or latest-version HTTP. */
export async function getInstallInventory(): Promise<InstallInventoryEntry[]> {
  const generation = ++inventoryGeneration;
  const checkedAt = Date.now();
  const rows = await invoke<InstallInventoryEntry[]>(
    "get_install_catalog_inventory",
  );
  if (!Array.isArray(rows))
    throw new Error("Installation inventory is unavailable");
  if (generation === inventoryGeneration) latestInventory = { rows, checkedAt };
  return rows;
}
