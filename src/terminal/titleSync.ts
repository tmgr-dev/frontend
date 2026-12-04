export const TITLE_SYNC_MS = 250;

export const createTitleSync = (
	send: (title: string) => unknown,
	delay = TITLE_SYNC_MS,
) => {
	let latest = '';
	let sent: string | null = null;
	let timer: ReturnType<typeof setTimeout> | undefined;
	const flush = () => {
		timer = undefined;
		if (latest === sent) return;
		sent = latest;
		void Promise.resolve(send(latest)).catch(() => undefined);
	};
	return {
		push(title: string) {
			latest = title;
			if (timer === undefined) timer = setTimeout(flush, delay);
		},
		dispose() {
			clearTimeout(timer);
			timer = undefined;
		},
	};
};

export const sendTerminalTitle = async (title: string): Promise<void> => {
	const { invoke } = await import('@tauri-apps/api/core');
	await invoke('terminal_set_title', { title });
};
