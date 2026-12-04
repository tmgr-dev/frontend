import type { RailKey } from './railState';

export const showScreen = async (screen: RailKey): Promise<void> => {
	try {
		const { invoke } = await import('@tauri-apps/api/core');
		await invoke('screen_show', { screen });
	} catch (error) {
		console.error(`Could not open ${screen}`, error);
	}
};
