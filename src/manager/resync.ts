export type ResyncSubscribe = (handler: () => void) => Promise<() => void>;

export const bindManagerResync = (
	subscribe: ResyncSubscribe,
	refresh: () => void,
): (() => void) => {
	let disposed = false;
	let unlisten: (() => void) | null = null;
	const trigger = () => {
		if (!disposed) refresh();
	};
	void subscribe(trigger).then((off) => {
		if (disposed) {
			off();
			return;
		}
		unlisten = off;
		trigger();
	});
	return () => {
		disposed = true;
		const off = unlisten;
		unlisten = null;
		off?.();
	};
};
