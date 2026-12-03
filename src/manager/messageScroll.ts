const EDGE_THRESHOLD = 12;
const INNER_STEP_RATIO = 0.85;

export interface MessageScrollInput {
	direction: 'prev' | 'next';
	scrollTop: number;
	clientHeight: number;
	scrollHeight: number;
	tops: number[];
}

export const planMessageScroll = ({
	direction,
	scrollTop,
	clientHeight,
	scrollHeight,
	tops,
}: MessageScrollInput): number | null => {
	if (!tops.length) return null;
	const maxTop = Math.max(0, scrollHeight - clientHeight);
	const inner = Math.round(clientHeight * INNER_STEP_RATIO);
	if (direction === 'next') {
		let current = -1;
		for (let i = 0; i < tops.length; i++) {
			if (tops[i] <= scrollTop + EDGE_THRESHOLD) current = i;
		}
		if (current >= 0) {
			const bottom =
				current + 1 < tops.length ? tops[current + 1] : scrollHeight;
			if (bottom - (scrollTop + clientHeight) > EDGE_THRESHOLD) {
				return Math.min(
					scrollTop + inner,
					Math.max(scrollTop, bottom - clientHeight),
					maxTop,
				);
			}
		}
		for (let i = 0; i < tops.length; i++) {
			if (tops[i] > scrollTop + EDGE_THRESHOLD)
				return Math.min(tops[i], maxTop);
		}
		return maxTop;
	}
	for (let i = tops.length - 1; i >= 0; i--) {
		if (tops[i] < scrollTop - EDGE_THRESHOLD) {
			if (i === 0) return 0;
			if (scrollTop - tops[i] <= clientHeight) return tops[i];
			return Math.max(tops[i], scrollTop - inner, 0);
		}
	}
	return 0;
};

export const AUTO_SCROLL_DEFAULT_PX = 20;
export const AUTO_SCROLL_MIN_PX = 8;
export const AUTO_SCROLL_MAX_PX = 120;
const AUTO_SCROLL_FACTOR = 1.4;

export const nextAutoScrollSpeed = (
	current: number,
	direction: 1 | -1,
): number => {
	const next =
		direction > 0 ? current * AUTO_SCROLL_FACTOR : current / AUTO_SCROLL_FACTOR;
	return Math.max(AUTO_SCROLL_MIN_PX, Math.min(AUTO_SCROLL_MAX_PX, next));
};
