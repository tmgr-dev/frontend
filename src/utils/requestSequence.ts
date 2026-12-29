/** Prevent late asynchronous results from updating a newer or disposed view. */
export function createRequestSequence() {
	let version = 0;
	let disposed = false;
	return {
		begin: () => ++version,
		isCurrent: (request: number) => !disposed && request === version,
		dispose: () => {
			disposed = true;
			version++;
		},
	};
}

/** Cancel stale or abandoned HTTP requests when re-fetching or unmounting a view. */
export function createAbortableScope() {
	let controller: AbortController | null = null;
	let disposed = false;

	const abort = () => {
		if (controller && !controller.signal.aborted) {
			controller.abort();
		}
		controller = null;
	};

	return {
		nextSignal: (): AbortSignal => {
			abort();
			const next = new AbortController();
			if (disposed) {
				next.abort();
				return next.signal;
			}
			controller = next;
			return next.signal;
		},
		abort,
		dispose: () => {
			disposed = true;
			abort();
		},
		isDisposed: () => disposed,
	};
}
