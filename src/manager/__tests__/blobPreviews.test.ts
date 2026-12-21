import { createBlobPreviews } from '../blobPreviews';
import type { Attachment, RoomRef } from '../types';

const room: RoomRef = { kind: 'manager', machine: 'mx_a' } as RoomRef;
const image = (sha256: string): Attachment => ({
	name: `${sha256}.png`,
	mime: 'image/png',
	size: 3,
	sha256,
});

describe('blob previews', () => {
	let created = 0;
	const revoked: string[] = [];
	beforeEach(() => {
		created = 0;
		revoked.length = 0;
		Object.assign(URL, {
			createObjectURL: () => `blob:${++created}`,
			revokeObjectURL: (url: string) => revoked.push(url),
		});
	});

	it('fetches each file once and shares the url', async () => {
		const fetch = jest.fn().mockResolvedValue(new Uint8Array([1, 2, 3]));
		const previews = createBlobPreviews(fetch);
		const [a, b] = await Promise.all([
			previews.load(room, image('aa')),
			previews.load(room, image('aa')),
		]);
		expect(a).toBe('blob:1');
		expect(b).toBe('blob:1');
		expect(fetch).toHaveBeenCalledTimes(1);
		expect(fetch).toHaveBeenCalledWith(room, 'aa');
	});

	it('returns null on failure and retries next time', async () => {
		const fetch = jest
			.fn()
			.mockRejectedValueOnce(new Error('file not found'))
			.mockResolvedValue(new Uint8Array([1]));
		const previews = createBlobPreviews(fetch);
		expect(await previews.load(room, image('bb'))).toBeNull();
		expect(await previews.load(room, image('bb'))).toBe('blob:1');
		expect(fetch).toHaveBeenCalledTimes(2);
	});

	it('revokes the oldest urls past the cap', async () => {
		const previews = createBlobPreviews(
			jest.fn().mockResolvedValue(new Uint8Array([1])),
		);
		for (let i = 0; i < 61; i += 1) {
			await previews.load(room, image(`s${i}`));
		}
		await Promise.resolve();
		expect(revoked).toEqual(['blob:1']);
	});
});
