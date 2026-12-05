import { isEmbedded } from '@/utils/embedded';

export const traceSwitch = (event: string): void => {
	void import('@tauri-apps/api/core')
		.then(({ invoke }) => invoke('screens_trace', { event }))
		.catch(() => {});
};

export const installSwitchTrace = (): void => {
	if (!isEmbedded()) return;
	traceSwitch(`loaded vis=${document.visibilityState}`);
	document.addEventListener('visibilitychange', () => {
		const state = document.visibilityState;
		traceSwitch(`visibility=${state}`);
		if (state !== 'visible') return;
		requestAnimationFrame(() => {
			traceSwitch('raf1');
			requestAnimationFrame(() => traceSwitch('raf2'));
		});
	});
};
