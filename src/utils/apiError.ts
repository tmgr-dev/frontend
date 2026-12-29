import { t } from '@/i18n';
import axios from 'axios';

interface ErrorLike {
	code?: string;
	name?: string;
	message?: string;
	config?: { url?: string; method?: string };
	response?: { status?: number; data?: { message?: string } };
	__CANCEL__?: boolean;
}

export function isAbortError(error: unknown): boolean {
	if (!error) return false;
	if (axios.isCancel(error)) return true;
	const err = error as ErrorLike;
	return (
		err.code === 'ERR_CANCELED' ||
		err.name === 'CanceledError' ||
		err.name === 'AbortError' ||
		err.__CANCEL__ === true
	);
}

export function isTimeoutError(error: unknown): boolean {
	if (!error || isAbortError(error)) return false;
	const err = error as ErrorLike;
	const status = err.response?.status;
	return (
		err.code === 'ECONNABORTED' ||
		err.code === 'ETIMEDOUT' ||
		status === 408 ||
		status === 504 ||
		(typeof err.message === 'string' && /timeout/i.test(err.message))
	);
}

export function isNetworkError(error: unknown): boolean {
	if (!error || isAbortError(error) || isTimeoutError(error)) return false;
	const err = error as ErrorLike;
	return (
		!err.response &&
		(err.code === 'ERR_NETWORK' ||
			(typeof err.message === 'string' && /network error/i.test(err.message)))
	);
}

export function formatApiError(
	error: unknown,
	fallback: string,
	translate: (key: string) => string = t,
): string {
	if (isTimeoutError(error)) {
		return translate('common.errors.timeout');
	}
	if (isNetworkError(error)) {
		return translate('common.errors.network');
	}
	const err = error as ErrorLike | null | undefined;
	const serverMessage = err?.response?.data?.message;
	if (typeof serverMessage === 'string' && serverMessage.trim()) {
		return serverMessage.trim();
	}
	return fallback;
}

export function reportApiError(context: string, error: unknown): void {
	if (isAbortError(error)) return;
	const err = error as ErrorLike | null | undefined;
	const method = (err?.config?.method ?? '').toUpperCase();
	const url = err?.config?.url ?? '';
	const status = err?.response?.status;
	const kind = isTimeoutError(error)
		? 'timeout'
		: isNetworkError(error)
			? 'network'
			: status
				? `http_${status}`
				: (err?.code ?? 'error');
	const target = [method, url].filter(Boolean).join(' ');
	const summary = `[tmgr:${context}] ${kind}${target ? ` ${target}` : ''}: ${err?.message ?? String(error)}`;
	// globalThis.console avoids terser drop_console stripping runtime API errors in prod.
	globalThis.console?.error?.(summary, error);
}
