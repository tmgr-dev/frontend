import { t } from '@/i18n';
import type { RunnerState, TermFrame } from '@/runner/api';
import { describeRunnerError } from '@/runner/errors';
import { describeState, sanitizeState, type StateView } from '@/runner/states';

export interface TermLike {
	write(data: string, done?: () => void): void;
	rows: number;
	modes?: { mouseTrackingMode: string; alternateScreen?: boolean };
	buffer?: { active: { type?: string } };
}

export interface TermHostApi {
	ack(seq: number): unknown;
	input(data: string, binary?: boolean): unknown;
	scroll(offset: number): unknown;
	detach(): unknown;
	openLink(url: string): unknown;
}

export interface HeaderState extends StateView {
	detail: string | null;
}

export interface TermView {
	setHeader(header: HeaderState): void;
	setScrollText(text: string | null): void;
	setNotice(text: string | null): void;
	showClosed(reason: string): void;
	hideClosed(): void;
	closeWindow(): void;
	setTransport?(mode: 'direct' | 'ws'): void;
}

export interface KeyEventLike {
	key: string;
	shiftKey: boolean;
	altKey?: boolean;
	ctrlKey?: boolean;
	metaKey?: boolean;
}

export interface AcceptedSuggestion {
	mode: 'append' | 'replace';
	text: string;
}

const WHEEL_STEP = 3;

export const scrollIndicatorText = (offset: number): string =>
	t('runnerTerminal.scrolledBack', offset);

export const createController = (deps: {
	term: TermLike;
	api: TermHostApi;
	view: TermView;
	acceptSuggestion?: (event: KeyEventLike) => AcceptedSuggestion | null;
	paste?: (text: string) => void;
}) => {
	const { term, api, view } = deps;
	let offset = 0;
	let max = 0;
	let closed = false;
	let noticeError: unknown = null;
	let hasNotice = false;
	let inputInFlight = false;
	let pendingInput: { data: string; binary: boolean }[] = [];

	const flushInput = () => {
		if (inputInFlight || closed || pendingInput.length === 0) return;
		const { data: chunk, binary } = pendingInput.shift()!;
		inputInFlight = true;
		Promise.resolve(binary ? api.input(chunk, true) : api.input(chunk))
			.then(
				() => {
					hasNotice = false;
					view.setNotice(null);
				},
				(error) => {
					const failure = describeRunnerError(error, 'input');
					if (failure.cancelled) return;
					hasNotice = true;
					noticeError = error;
					view.setNotice(failure.text);
				},
			)
			.finally(() => {
				inputInFlight = false;
				flushInput();
			});
	};

	const isAltScreen = () =>
		term.buffer?.active.type === 'alternate' ||
		Boolean(term.modes?.alternateScreen);

	const scrollTo = (target: number) => {
		if (isAltScreen() && target > 0) return;
		const next = Math.max(0, Math.min(max, target));
		if (next === offset) return;
		void api.scroll(next);
	};

	const queueInput = (data: string, binary: boolean) => {
		if (closed || data.length === 0) return;
		const last = pendingInput[pendingInput.length - 1];
		if (last && last.binary === binary) last.data += data;
		else pendingInput.push({ data, binary });
		flushInput();
	};

	const onInput = (data: string) => queueInput(data, false);

	return {
		handleFrame(frame: TermFrame) {
			switch (frame.type) {
				case 'data':
					term.write(frame.data, () => void api.ack(frame.seq));
					break;
				case 'state':
					view.setHeader({
						...describeState(sanitizeState(frame.state as RunnerState)),
						detail: frame.state.detail,
					});
					break;
				case 'scroll':
					offset = frame.offset;
					max = frame.max;
					view.setScrollText(offset > 0 ? scrollIndicatorText(offset) : null);
					break;
				case 'closed':
					closed = true;
					pendingInput = [];
					view.showClosed(frame.reason);
					break;
				case 'transport':
					view.setTransport?.(frame.mode);
					break;
			}
		},
		onInput,
		onBinary: (data: string) => queueInput(data, true),
		mouseTracking: () =>
			!['none', 'x10'].includes(term.modes?.mouseTrackingMode ?? 'none'),
		wheel(deltaY: number) {
			if (deltaY === 0) return;
			scrollTo(offset + (deltaY < 0 ? WHEEL_STEP : -WHEEL_STEP));
		},
		handleKey(event: KeyEventLike): boolean {
			const accepted = deps.acceptSuggestion?.(event);
			if (accepted) {
				if (accepted.mode === 'replace') {
					onInput('\x15');
					deps.paste?.(accepted.text);
				} else onInput(accepted.text);
				return true;
			}
			const page = Math.max(1, term.rows - 1);
			if (event.shiftKey && event.key === 'PageUp') {
				scrollTo(offset + page);
				return true;
			}
			if (event.shiftKey && event.key === 'PageDown') {
				scrollTo(offset - page);
				return true;
			}
			if (event.key === 'End' && !event.shiftKey && offset > 0) {
				scrollTo(0);
				return true;
			}
			return false;
		},
		openLink(url: string) {
			void api.openLink(url);
		},
		async detach() {
			await api.detach();
			view.closeWindow();
		},
		relocalize() {
			if (offset > 0) view.setScrollText(scrollIndicatorText(offset));
			if (hasNotice)
				view.setNotice(describeRunnerError(noticeError, 'input').text);
		},
		reopened() {
			closed = false;
			offset = 0;
			max = 0;
			hasNotice = false;
			pendingInput = [];
			view.hideClosed();
			view.setScrollText(null);
			view.setNotice(null);
		},
	};
};
