import { isDesktopApp } from '@/utils/desktop';

export const suspendDocked = async (on: boolean): Promise<void> => {
	if (!isDesktopApp()) return;
	try {
		const { invoke } = await import('@tauri-apps/api/core');
		await invoke('screens_suspend', { suspend: on });
	} catch {}
};
