import type { Attachment, RoomRef } from './types';

export type BlobFetcher = (
	room: RoomRef,
	sha256: string,
) => Promise<ArrayBuffer | Uint8Array>;

const MAX_ENTRIES = 60;
const MAX_PARALLEL = 2;

export const createBlobPreviews = (fetch: BlobFetcher) => {
	const urls = new Map<string, Promise<string | null>>();
	const queue: (() => void)[] = [];
	let running = 0;

	const pump = () => {
		while (running < MAX_PARALLEL && queue.length) {
			running += 1;
			queue.shift()!();
		}
	};

	const limited = <T>(task: () => Promise<T>): Promise<T> =>
		new Promise<T>((resolve, reject) => {
			queue.push(() => {
				task()
					.then(resolve, reject)
					.finally(() => {
						running -= 1;
						pump();
					});
			});
			pump();
		});

	const evict = () => {
		while (urls.size > MAX_ENTRIES) {
			const [oldest, url] = urls.entries().next().value as [
				string,
				Promise<string | null>,
			];
			urls.delete(oldest);
			void url.then((u) => u && URL.revokeObjectURL(u));
		}
	};

	return {
		load(room: RoomRef, attachment: Attachment): Promise<string | null> {
			const key = attachment.sha256;
			const hit = urls.get(key);
			if (hit) {
				urls.delete(key);
				urls.set(key, hit);
				return hit;
			}
			const pending = limited(() => fetch(room, key))
				.then((bytes) =>
					URL.createObjectURL(
						new Blob([bytes], {
							type: attachment.mime || 'application/octet-stream',
						}),
					),
				)
				.catch(() => {
					urls.delete(key);
					return null;
				});
			urls.set(key, pending);
			evict();
			return pending;
		},
	};
};

export type BlobPreviews = ReturnType<typeof createBlobPreviews>;

let shared: BlobPreviews | null = null;

export const sharedBlobPreviews = (): BlobPreviews => {
	shared ??= createBlobPreviews((room, sha256) =>
		import('./api').then((api) => api.managerGetBlob(room, sha256)),
	);
	return shared;
};
