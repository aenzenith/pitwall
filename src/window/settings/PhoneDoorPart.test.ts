// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createApp, h, nextTick, reactive, type App } from "vue";
import type { PhoneStatus, Snapshot } from "../../lib/types";

const api = vi.hoisted(() => ({
  phoneStatus: vi.fn(), phoneDoorSet: vi.fn(), phonePairStart: vi.fn(), phonePairAnswer: vi.fn(),
  phonePairCancel: vi.fn(), phoneDeviceSet: vi.fn(), phoneDeviceNames: vi.fn(), phoneDeviceRemove: vi.fn(), phoneCut: vi.fn(), phoneRekey: vi.fn(),
}));
vi.mock("../../lib/store", async () => ({ api, snapshot: (await import("vue")).ref(null), visible: (await import("vue")).ref(true) }));
vi.mock("../../lib/i18n", () => ({ t: (key: string, params?: Record<string, unknown>) => key + (params ? JSON.stringify(params) : "") }));
vi.mock("../../components/KitSelect.vue", () => ({ default: { props: ["value", "options", "label"], emits: ["pick"], template: '<button type="button" data-h="field" :aria-label="label" @click="$emit(\'pick\', value === \'unlimited\' ? \'5\' : \'unlimited\')">{{ value }}</button>' } }));

import { snapshot, visible } from "../../lib/store";
import PhoneDoorPart from "./PhoneDoorPart.vue";
import PhonePairDialog from "./PhonePairDialog.vue";
import PhoneRights from "./PhoneRights.vue";
import PhoneTabMark from "../PhoneTabMark.vue";

const door = { on: true, lan: true, tailscale: true, port: 47631, shells: true, grantIdle: 5, grantMax: 30 };
const base = (): PhoneStatus => ({ on: true, listening: true, port: 47631, problem: null, hosts: [{ address: "192.168.1.2", path: "lan" }], pairing: null, devices: [], key: "aabb" });
let app: App | undefined;
let host: HTMLDivElement;
async function flush(): Promise<void> { for (let i = 0; i < 12; i++) await Promise.resolve(); await nextTick(); }
function mount(component: Parameters<typeof h>[0], props: Record<string, unknown> = {}): void {
  host = document.createElement("div"); document.body.append(host);
  app = createApp({ render: () => h(component, props) }); app.mount(host);
}
function button(text: string): HTMLButtonElement {
  const found = [...document.querySelectorAll("button")].find(each => each.textContent === text);
  if (!found) throw new Error(`Missing button ${text}`);
  return found;
}
beforeEach(() => {
  vi.useFakeTimers(); vi.resetAllMocks();
  Object.defineProperty(document, "hidden", { configurable: true, value: false });
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; this.dispatchEvent(new Event("close")); };
  snapshot.value = { settings: { phoneDoor: { ...door } }, language: "en" } as Snapshot;
  visible.value = true;
  api.phoneStatus.mockResolvedValue(base());
  api.phonePairCancel.mockResolvedValue(undefined);
});
afterEach(() => { app?.unmount(); app = undefined; document.body.innerHTML = ""; vi.useRealTimers(); });

describe("phone door visibility and settings", () => {
  it("polls only the shown tab, changes cadence during pairing, and stops when hidden", async () => {
    const props = reactive({ seen: false }); mount(PhoneDoorPart, props); await flush();
    expect(api.phoneStatus).not.toHaveBeenCalled();
    props.seen = true; await flush(); expect(api.phoneStatus).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1000); expect(api.phoneStatus).toHaveBeenCalledTimes(2);
    button("phoneDoor.pair").click(); await flush(); const opened = api.phoneStatus.mock.calls.length;
    await vi.advanceTimersByTimeAsync(500); expect(api.phoneStatus).toHaveBeenCalledTimes(opened + 1);
    props.seen = false; await flush(); const hidden = api.phoneStatus.mock.calls.length;
    await vi.advanceTimersByTimeAsync(4000); expect(api.phoneStatus).toHaveBeenCalledTimes(hidden);
    expect(api.phonePairCancel).toHaveBeenCalled();
  });
  it("stops for the native window's visibility and resumes with a fresh status", async () => {
    mount(PhoneDoorPart, { seen: true }); await flush(); visible.value = false; await flush();
    await vi.advanceTimersByTimeAsync(3000); expect(api.phoneStatus).toHaveBeenCalledTimes(1);
    visible.value = true; await flush(); expect(api.phoneStatus).toHaveBeenCalledTimes(2);
  });
  it("does not overlap slow requests or poll after unmount", async () => {
    let resolve!: (status: PhoneStatus) => void;
    api.phoneStatus.mockImplementation(() => new Promise<PhoneStatus>(done => { resolve = done; }));
    mount(PhoneDoorPart, { seen: true }); await flush(); await vi.advanceTimersByTimeAsync(4000);
    expect(api.phoneStatus).toHaveBeenCalledTimes(1);
    app!.unmount(); app = undefined; resolve(base()); await flush(); await vi.advanceTimersByTimeAsync(4000);
    expect(api.phoneStatus).toHaveBeenCalledTimes(1);
  });
  it("sends the complete door and rejects invalid port input", async () => {
    mount(PhoneDoorPart, { seen: true }); await flush();
    const input = host.querySelector<HTMLInputElement>('input[type="number"]')!;
    input.value = "1023"; input.dispatchEvent(new Event("change", { bubbles: true })); await flush();
    expect(api.phoneDoorSet).not.toHaveBeenCalled(); expect(host.textContent).toContain("phoneDoor.portInvalid");
    input.value = "65535"; input.dispatchEvent(new Event("change", { bubbles: true })); await flush();
    expect(api.phoneDoorSet).toHaveBeenCalledWith({ ...door, port: 65535 });
    host.querySelector<HTMLButtonElement>('[aria-label="phoneDoor.grantIdle"]')!.click(); await flush();
    expect(api.phoneDoorSet).toHaveBeenLastCalledWith({ ...door, port: 65535, grantIdle: null });
  });
  it("keeps the previous switch setting and reports a failed save", async () => {
    api.phoneDoorSet.mockRejectedValue(new Error("offline")); mount(PhoneDoorPart, { seen: true }); await flush();
    host.querySelector<HTMLInputElement>('[role="switch"]')!.click(); await flush();
    expect(host.querySelector<HTMLInputElement>('[role="switch"]')!.checked).toBe(true);
    expect(host.textContent).toContain("phoneDoor.error");
  });
  it("confirms removal and key renewal and disconnects the chosen phone", async () => {
    const status = base(); status.devices = [{ id: "pixel", name: "Pixel 9", level: "manage", terminal: "write", voice: true, pairedAt: 0, seen: null, connected: true, watching: [], key: "ccdd", wake: true, wakeEvents: ["asked"], news: false, names: false }];
    api.phoneStatus.mockResolvedValue(status); mount(PhoneDoorPart, { seen: true }); await flush();
    // Names on the lock screen are this phone's alone, off until the user turns them on here.
    const names = [...host.querySelectorAll("label")].find((row) => row.textContent?.includes("phoneDoor.names"))!.querySelector<HTMLInputElement>('[role="switch"]')!;
    expect(names.checked).toBe(false); names.click(); await flush();
    expect(api.phoneDeviceNames).toHaveBeenCalledWith("pixel", true);
    button("phoneDoor.cut").click(); await flush(); expect(api.phoneCut).toHaveBeenCalledWith("pixel");
    button("phoneDoor.remove").click(); await flush(); expect(api.phoneDeviceRemove).not.toHaveBeenCalled();
    document.querySelector<HTMLDialogElement>("dialog")!.querySelectorAll("button")[1].click(); await flush();
    expect(api.phoneDeviceRemove).toHaveBeenCalledWith("pixel");
    button("phoneDoor.rekey").click(); await flush(); expect(api.phoneRekey).not.toHaveBeenCalled();
    document.querySelector<HTMLDialogElement>("dialog")!.querySelectorAll("button")[1].click(); await flush(); expect(api.phoneRekey).toHaveBeenCalledOnce();
  });
});

describe("phone pairing and rights", () => {
  it("disables writing outside manage and lowers writing when access is reduced", async () => {
    const change = vi.fn(); const props = reactive({ level: "watch", terminal: "off", onChange: change });
    mount(PhoneRights, props); await flush(); expect(button("phoneDoor.terminal.write").disabled).toBe(true);
    props.level = "manage"; props.terminal = "write"; await flush(); expect(button("phoneDoor.terminal.write").disabled).toBe(false);
    button("phoneDoor.level.answer").click(); expect(change).toHaveBeenCalledWith({ level: "answer", terminal: "watch" });
  });
  it("draws the local QR, shows the countdown and SAS, and answers with the chosen confirmation", async () => {
    const status = base(); status.pairing = { qr: "pitwall:test", until: Date.now() + 120000, stage: "waiting", sas: null, name: null };
    api.phonePairStart.mockResolvedValue(status);
    const props = reactive({ status: base(), now: Date.now(), onStatus: (value: PhoneStatus) => { props.status = value; } });
    mount(PhonePairDialog, props); button("phoneDoor.showCode").click(); await flush();
    expect(api.phonePairStart).toHaveBeenCalledWith("watch", "off"); expect(document.querySelector("svg path")?.getAttribute("d")).toBeTruthy();
    expect(document.body.textContent).toContain('"seconds":120');
    props.status = { ...status, pairing: { ...status.pairing!, stage: "confirm", sas: "012345", name: "Pixel 9" } }; await flush();
    expect(document.body.textContent).toContain("012 345"); expect(document.body.textContent).toContain("Pixel 9");
    button("phoneDoor.confirmPair").click(); await flush(); expect(api.phonePairAnswer).toHaveBeenCalledWith(true);
    button("phoneDoor.refuse").click(); await flush(); expect(api.phonePairAnswer).toHaveBeenLastCalledWith(false);
    for (const stage of ["paired", "refused", "expired", "failed"] as const) {
      props.status.pairing!.stage = stage; await flush(); expect(document.body.textContent).toContain(`phoneDoor.stage.${stage}`);
      expect([...document.querySelectorAll("button")].some(each => each.textContent === "phoneDoor.retry")).toBe(stage !== "paired");
    }
  });
  it("cancels again after a start that completes after the sheet has closed", async () => {
    let resolve!: (value: PhoneStatus) => void;
    api.phonePairStart.mockImplementation(() => new Promise<PhoneStatus>(done => { resolve = done; }));
    mount(PhonePairDialog, { status: null, now: Date.now() }); button("phoneDoor.showCode").click(); await flush();
    app!.unmount(); app = undefined; expect(api.phonePairCancel).toHaveBeenCalledTimes(1);
    resolve(base()); await flush(); expect(api.phonePairCancel).toHaveBeenCalledTimes(2);
  });
});


describe("a phone mark on a terminal", () => {
  it("names the watching device, marks writing, and disconnects all phones through its menu", async () => {
    snapshot.value!.phoneTabs = [{ tab: 42, writing: false, device: "Pixel 9" }];
    mount(PhoneTabMark, { tab: 42 }); await flush();
    const mark = host.querySelector<HTMLButtonElement>("button")!;
    expect(mark.title).toContain("phoneDoor.watching"); expect(mark.title).toContain("Pixel 9");
    expect(mark.classList.contains("writing")).toBe(false);
    snapshot.value!.phoneTabs[0].writing = true; await flush();
    expect(mark.title).toContain("phoneDoor.writing"); expect(mark.classList.contains("writing")).toBe(true);
    mark.click(); await flush(); document.querySelector<HTMLElement>('[role="menuitem"]')!.click(); await flush();
    expect(api.phoneCut).toHaveBeenCalledWith();
  });
  it("keeps the existing mark when no phone watches the tab", async () => {
    host = document.createElement("div"); document.body.append(host);
    app = createApp({ render: () => h(PhoneTabMark, { tab: 42 }, { default: () => h("span", { class: "radio" }, "radio") }) }); app.mount(host);
    expect(host.querySelector(".radio")).not.toBeNull(); expect(host.querySelector("button")).toBeNull();
  });
});
