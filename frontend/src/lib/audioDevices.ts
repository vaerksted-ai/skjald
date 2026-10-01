/**
 * Audio device choices, as the core stores and lists them (get_audio_devices,
 * recording_preferences.rs). A stored choice is the device's name with its direction
 * appended, "AirPods (input)"; `null` means the system default.
 */

export interface AudioDevice {
  name: string;
  device_type: 'Input' | 'Output';
}

export interface SelectedDevices {
  micDevice: string | null;
  systemDevice: string | null;
}

/** Which of the two choices a picker edits. */
export type DeviceRole = 'microphone' | 'system';

const ROLE_TYPE: Record<DeviceRole, AudioDevice['device_type']> = { microphone: 'Input', system: 'Output' };

/** The devices a role can pick from. */
export function devicesFor(role: DeviceRole, devices: readonly AudioDevice[]): AudioDevice[] {
  return devices.filter((d) => d.device_type === ROLE_TYPE[role]);
}

/** The stored form of a choice: "AirPods (input)". */
export function deviceValue(device: AudioDevice): string {
  return `${device.name} (${device.device_type.toLowerCase()})`;
}

/** The device's plain name, from a stored choice. */
export function deviceName(value: string): string {
  return value.replace(/ \((input|output)\)$/, '');
}

/**
 * Forgets a chosen device that is no longer connected (AirPods that have gone), so a start
 * never asks for a name the core cannot open. A direction with no devices at all is left
 * alone: an empty list is more likely a failed listing than an unplugged machine. Returns the
 * same object when nothing changed.
 */
export function withoutMissingDevices(selected: SelectedDevices, devices: readonly AudioDevice[]): SelectedDevices {
  const inputs = devicesFor('microphone', devices);
  const outputs = devicesFor('system', devices);
  const micGone = selected.micDevice !== null && inputs.length > 0 && !inputs.some((d) => deviceValue(d) === selected.micDevice);
  const systemGone =
    selected.systemDevice !== null && outputs.length > 0 && !outputs.some((d) => deviceValue(d) === selected.systemDevice);
  if (!micGone && !systemGone) return selected;
  return {
    micDevice: micGone ? null : selected.micDevice,
    systemDevice: systemGone ? null : selected.systemDevice,
  };
}

/**
 * What the row says: the chosen device's name; for the default, the device's own name when
 * there is only one, else "Default microphone" / "Default system audio".
 */
export function selectedDeviceLabel(
  role: DeviceRole,
  selected: string | null,
  devices: readonly AudioDevice[],
): string {
  if (selected) return deviceName(selected);
  const only = devicesFor(role, devices);
  if (only.length === 1) return only[0].name;
  return role === 'microphone' ? 'Default microphone' : 'Default system audio';
}

/** Bluetooth headsets and their category, for the analytics events a pick sends. */
export function deviceMetadata(name: string): { isBluetooth: boolean; category: 'default' | 'airpods' | 'bluetooth' | 'wired' } {
  const lower = name.toLowerCase();
  const isBluetooth =
    lower.includes('airpods') ||
    lower.includes('bluetooth') ||
    lower.includes('wireless') ||
    lower.includes('wh-') || // Sony WH-* series
    lower.includes('bt ');
  if (name === 'default') return { isBluetooth, category: 'default' };
  if (lower.includes('airpods')) return { isBluetooth, category: 'airpods' };
  return { isBluetooth, category: isBluetooth ? 'bluetooth' : 'wired' };
}
