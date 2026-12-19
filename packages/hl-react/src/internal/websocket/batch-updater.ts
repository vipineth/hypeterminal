type FlushCallback<T> = (items: T[]) => void;

interface BatchedUpdater<T> {
	add: (item: T) => void;
	flush: () => void;
	destroy: () => void;
}

const scheduleFrame =
	typeof requestAnimationFrame === "function" ? requestAnimationFrame : (cb: () => void) => setTimeout(cb, 16);

const cancelFrame =
	typeof cancelAnimationFrame === "function" ? cancelAnimationFrame : (id: number) => clearTimeout(id);

export function createBatchedUpdater<T>(flush: FlushCallback<T>): BatchedUpdater<T> {
	let buffer: T[] = [];
	let rafId: number | null = null;

	function scheduleFlush() {
		if (rafId !== null) return;
		rafId = scheduleFrame(() => {
			rafId = null;
			if (buffer.length > 0) {
				const items = buffer;
				buffer = [];
				flush(items);
			}
		}) as number;
	}

	return {
		add: (item: T) => {
			buffer.push(item);
			scheduleFlush();
		},
		flush: () => {
			if (rafId !== null) {
				cancelFrame(rafId);
				rafId = null;
			}
			if (buffer.length > 0) {
				const items = buffer;
				buffer = [];
				flush(items);
			}
		},
		destroy: () => {
			if (rafId !== null) {
				cancelFrame(rafId);
				rafId = null;
			}
			buffer = [];
		},
	};
}

export function createThrottledUpdater<T>(
	callback: (item: T) => void,
	intervalMs = 16,
): BatchedUpdater<T> & { reset: () => void } {
	let lastItem: T | null = null;
	let timeoutId: ReturnType<typeof setTimeout> | null = null;
	let lastCallTime = 0;

	function reset() {
		if (timeoutId !== null) clearTimeout(timeoutId);
		timeoutId = null;
		lastItem = null;
		lastCallTime = 0;
	}

	function scheduleUpdate() {
		if (timeoutId !== null) return;

		const now = Date.now();
		const elapsed = now - lastCallTime;

		if (elapsed >= intervalMs) {
			if (lastItem !== null) {
				callback(lastItem);
				lastItem = null;
				lastCallTime = now;
			}
		} else {
			timeoutId = setTimeout(() => {
				timeoutId = null;
				if (lastItem !== null) {
					callback(lastItem);
					lastItem = null;
					lastCallTime = Date.now();
				}
			}, intervalMs - elapsed);
		}
	}

	return {
		add: (item: T) => {
			lastItem = item;
			scheduleUpdate();
		},
		flush: () => {
			if (timeoutId !== null) {
				clearTimeout(timeoutId);
				timeoutId = null;
			}
			if (lastItem !== null) {
				callback(lastItem);
				lastItem = null;
			}
		},
		reset,
		destroy: reset,
	};
}
