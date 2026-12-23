import type { Key } from "./i18n";
import { isMac, isWindows } from "./platform";

/** The switch of an agent's fuel by the icon: text beside it on macOS and Linux, on Windows the
 * icon's tip alone. */
export const FUEL_IN_BAR: Key = isMac ? "settings.fuelInBar" : isWindows ? "settings.fuelInBar.windows" : "settings.fuelInBar.tray";
