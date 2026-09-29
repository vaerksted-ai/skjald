import { describe, expect, mock, test } from 'bun:test';
import { act, create } from 'react-test-renderer';
import { useSaveOnUnmount } from '../../src/hooks/useSaveOnUnmount';

function Probe({ isDirty, save }: { isDirty: boolean; save: () => Promise<unknown> | void }) {
  useSaveOnUnmount(isDirty, save);
  return null;
}

async function mount(isDirty: boolean, save: () => Promise<unknown> | void) {
  let renderer!: ReturnType<typeof create>;
  await act(async () => { renderer = create(<Probe isDirty={isDirty} save={save} />); });
  return renderer;
}

describe('saving unsaved edits when leaving', () => {
  test('saves once when unmounted while dirty', async () => {
    const save = mock(async () => {});
    const renderer = await mount(true, save);
    expect(save).not.toHaveBeenCalled();
    await act(async () => renderer.unmount());
    expect(save).toHaveBeenCalledTimes(1);
  });

  test('does nothing when unmounted clean', async () => {
    const save = mock(async () => {});
    const renderer = await mount(false, save);
    await act(async () => renderer.unmount());
    expect(save).not.toHaveBeenCalled();
  });

  test('uses the latest dirty state, not the state at mount', async () => {
    const save = mock(async () => {});
    const renderer = await mount(true, save);
    await act(async () => { renderer.update(<Probe isDirty={false} save={save} />); });
    await act(async () => renderer.unmount());
    expect(save).not.toHaveBeenCalled();
  });

  test('calls the latest save function, not a stale closure', async () => {
    const first = mock(async () => {});
    const second = mock(async () => {});
    const renderer = await mount(true, first);
    await act(async () => { renderer.update(<Probe isDirty={true} save={second} />); });
    await act(async () => renderer.unmount());
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledTimes(1);
  });

  test.each([
    ['rejects', async () => { throw new Error('backend down'); }],
    ['throws synchronously', () => { throw new Error('backend down'); }],
  ] as const)('a save that %s is reported, not thrown out of the unmount', async (_label, failing) => {
    const save = mock(failing as () => Promise<unknown> | void);
    const logged = mock(() => {});
    const realError = console.error;
    console.error = logged;
    try {
      const renderer = await mount(true, save);
      await act(async () => renderer.unmount());
      await new Promise(resolve => setTimeout(resolve, 0));
    } finally {
      console.error = realError;
    }
    expect(save).toHaveBeenCalledTimes(1);
    expect(logged).toHaveBeenCalledTimes(1);
  });
});
