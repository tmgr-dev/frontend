/**
 * @jest-environment jsdom
 */
import { computed } from 'vue';
import { createDecisionCardTitleResolver } from '../decisionCardTitles';
import {
	addDecisionCardPills,
	extractDecisionCardIds,
	renderBody,
} from '../format';

const CARD_A = 'c_0123456789abcdef0123456789abcdef';
const CARD_B = 'c_fedcba9876543210fedcba9876543210';
const CARD_C = 'c_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa';
const CARD_D = 'c_bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb';

const flushAsync = async () => {
	await new Promise((resolve) => setTimeout(resolve, 0));
};

const parseFragment = (html: string): HTMLDivElement => {
	const root = document.createElement('div');
	root.innerHTML = html;
	return root;
};

describe('createDecisionCardTitleResolver', () => {
	it('reactively updates Vue computed pills from raw ID fallback to resolved title', async () => {
		const fetchCard = jest.fn(async (id: string) => ({
			title: id === CARD_A ? 'Approve staging deploy' : 'Other card',
			state: 'open' as const,
		}));
		const resolver = createDecisionCardTitleResolver({
			fetchCard,
			isAvailable: () => true,
		});

		const html = renderBody(`Check ${CARD_A}`);
		resolver.prefetch(extractDecisionCardIds(html));

		const rendered = computed(() =>
			addDecisionCardPills(html, 'Open in Decisions', resolver.peekTitle),
		);

		const beforePill = parseFragment(rendered.value).querySelector(
			'.decision-card-pill',
		)!;
		expect(beforePill.textContent).toBe(CARD_A);

		await flushAsync();

		const afterPill = parseFragment(rendered.value).querySelector<HTMLElement>(
			'.decision-card-pill',
		)!;
		expect(afterPill.textContent).toBe('Approve staging deploy');
		expect(afterPill.title).toBe(`Approve staging deploy (${CARD_A})`);
		expect(afterPill.dataset.decisionCard).toBe(CARD_A);
		expect(fetchCard).toHaveBeenCalledTimes(1);
		expect(fetchCard).toHaveBeenCalledWith(CARD_A);
	});

	it('deduplicates concurrent lookups and caches resolved titles', async () => {
		let resolveFetch!: (value: { title: string; state: 'open' }) => void;
		const fetchCard = jest.fn(
			() =>
				new Promise<{ title: string; state: 'open' }>((resolve) => {
					resolveFetch = resolve;
				}),
		);
		const resolver = createDecisionCardTitleResolver({
			fetchCard,
			isAvailable: () => true,
		});

		expect(resolver.getTitle(CARD_A)).toBeUndefined();
		expect(resolver.getTitle(CARD_A)).toBeUndefined();
		resolver.prefetch([CARD_A, CARD_A]);
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(1);

		expect(resolver.getTitle(CARD_A)).toBeUndefined();
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(1);

		resolveFetch({ title: 'Cached title', state: 'open' });
		await flushAsync();

		expect(resolver.getTitle(CARD_A)).toBe('Cached title');
		expect(resolver.getTitle(CARD_A)).toBe('Cached title');
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(1);
	});

	it('gracefully falls back and negative-caches missing/deleted cards until TTL expires', async () => {
		let clock = 1_000;
		const fetchCard = jest
			.fn()
			.mockRejectedValueOnce(new Error('card not found'))
			.mockResolvedValueOnce({ title: 'Recreated card', state: 'open' });

		const resolver = createDecisionCardTitleResolver({
			fetchCard,
			isAvailable: () => true,
			negativeTtlMs: 30_000,
			now: () => clock,
		});

		expect(resolver.getTitle(CARD_A)).toBeUndefined();
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(1);
		expect(resolver.getTitle(CARD_A)).toBeUndefined();

		clock += 15_000;
		expect(resolver.getTitle(CARD_A)).toBeUndefined();
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(1);

		clock += 20_000;
		expect(resolver.getTitle(CARD_A)).toBeUndefined();
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(2);
		expect(resolver.getTitle(CARD_A)).toBe('Recreated card');
	});

	it('ignores invalid card IDs and skips fetching when desktop IPC is unavailable', async () => {
		const fetchCard = jest.fn(async () => ({
			title: 'Should not be called',
			state: 'open' as const,
		}));

		const unavailable = createDecisionCardTitleResolver({
			fetchCard,
			isAvailable: () => false,
		});
		expect(unavailable.getTitle(CARD_A)).toBeUndefined();
		await flushAsync();
		expect(fetchCard).not.toHaveBeenCalled();

		const available = createDecisionCardTitleResolver({
			fetchCard,
			isAvailable: () => true,
		});
		expect(available.getTitle('not-a-card')).toBeUndefined();
		expect(available.getTitle('c_short')).toBeUndefined();
		await flushAsync();
		expect(fetchCard).not.toHaveBeenCalled();
	});

	it('enforces bounded concurrency across batched card lookups', async () => {
		let inFlightCount = 0;
		let maxObserved = 0;
		const resolvers: Array<() => void> = [];
		const fetchCard = jest.fn(
			(id: string) =>
				new Promise<{ title: string; state: 'open' }>((resolve) => {
					inFlightCount += 1;
					maxObserved = Math.max(maxObserved, inFlightCount);
					resolvers.push(() => {
						inFlightCount -= 1;
						resolve({ title: `Title ${id.slice(0, 6)}`, state: 'open' });
					});
				}),
		);

		const resolver = createDecisionCardTitleResolver({
			fetchCard,
			isAvailable: () => true,
			concurrency: 2,
		});

		resolver.prefetch([CARD_A, CARD_B, CARD_C, CARD_D]);
		await flushAsync();
		expect(maxObserved).toBe(2);
		expect(fetchCard).toHaveBeenCalledTimes(2);

		resolvers.shift()!();
		resolvers.shift()!();
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(4);
		expect(maxObserved).toBe(2);

		while (resolvers.length > 0) resolvers.shift()!();
		await flushAsync();
		expect(resolver.peekTitle(CARD_D)).toBe(`Title ${CARD_D.slice(0, 6)}`);
	});

	it('evicts oldest entries beyond maxEntries and ignores stale responses after clear()', async () => {
		let resolveStale!: (value: { title: string; state: 'open' }) => void;
		const fetchCard = jest
			.fn()
			.mockImplementationOnce(
				() =>
					new Promise<{ title: string; state: 'open' }>((resolve) => {
						resolveStale = resolve;
					}),
			)
			.mockResolvedValueOnce({ title: 'Card A', state: 'open' })
			.mockResolvedValueOnce({ title: 'Card B', state: 'open' })
			.mockResolvedValueOnce({ title: 'Card C', state: 'open' });

		const resolver = createDecisionCardTitleResolver({
			fetchCard,
			isAvailable: () => true,
			maxEntries: 2,
		});

		resolver.getTitle(CARD_A);
		await flushAsync();
		resolver.clear();
		resolveStale({ title: 'Stale title', state: 'open' });
		await flushAsync();
		expect(resolver.peekTitle(CARD_A)).toBeUndefined();

		resolver.prefetch([CARD_A, CARD_B, CARD_C]);
		await flushAsync();
		expect(resolver.peekTitle(CARD_A)).toBeUndefined();
		expect(resolver.peekTitle(CARD_B)).toBe('Card B');
		expect(resolver.peekTitle(CARD_C)).toBe('Card C');
	});

	it('does not trigger refetch loops on eviction when rendering with peekTitle', async () => {
		const fetchCard = jest.fn(async (id: string) => ({
			title: `Title ${id.slice(0, 6)}`,
			state: 'open' as const,
		}));
		const resolver = createDecisionCardTitleResolver({
			fetchCard,
			isAvailable: () => true,
			maxEntries: 2,
		});

		const renderedA = computed(() =>
			addDecisionCardPills(
				renderBody(`First ${CARD_A}`),
				'Open in Decisions',
				resolver.peekTitle,
			),
		);
		resolver.prefetch([CARD_A]);
		await flushAsync();
		expect(renderedA.value).toContain(`Title ${CARD_A.slice(0, 6)}`);
		expect(fetchCard).toHaveBeenCalledTimes(1);

		resolver.prefetch([CARD_B, CARD_C]);
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(3);
		expect(renderedA.value).toContain(CARD_A);
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(3);
	});

	it('drains newly queued requests after clear() once full stale concurrency slots finish', async () => {
		let resolveStale!: (value: { title: string; state: 'open' }) => void;
		const fetchCard = jest
			.fn()
			.mockImplementationOnce(
				() =>
					new Promise<{ title: string; state: 'open' }>((resolve) => {
						resolveStale = resolve;
					}),
			)
			.mockResolvedValueOnce({ title: 'Fresh after clear', state: 'open' });

		const resolver = createDecisionCardTitleResolver({
			fetchCard,
			isAvailable: () => true,
			concurrency: 1,
		});

		resolver.prefetch([CARD_A]);
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(1);

		resolver.clear();
		resolver.prefetch([CARD_B]);
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(1);

		resolveStale({ title: 'Stale A', state: 'open' });
		await flushAsync();
		expect(fetchCard).toHaveBeenCalledTimes(2);
		expect(resolver.peekTitle(CARD_A)).toBeUndefined();
		expect(resolver.peekTitle(CARD_B)).toBe('Fresh after clear');
	});
});
