export type PanelPosition = {
	left: number;
	top: number;
};

/** Clamp a floating panel position so it stays within its container bounds. */
export function clampPanelPosition(
	left: number,
	top: number,
	panelWidth: number,
	panelHeight: number,
	containerWidth: number,
	containerHeight: number,
): PanelPosition {
	const safeLeft = Number.isFinite(left) ? left : 0;
	const safeTop = Number.isFinite(top) ? top : 0;
	if (
		!Number.isFinite(containerWidth) ||
		!Number.isFinite(containerHeight) ||
		containerWidth <= 0 ||
		containerHeight <= 0
	) {
		return {
			left: Math.max(0, safeLeft),
			top: Math.max(0, safeTop),
		};
	}
	const safePanelW =
		Number.isFinite(panelWidth) && panelWidth > 0 ? panelWidth : 0;
	const safePanelH =
		Number.isFinite(panelHeight) && panelHeight > 0 ? panelHeight : 0;
	const maxLeft = Math.max(0, containerWidth - safePanelW);
	const maxTop = Math.max(0, containerHeight - safePanelH);
	return {
		left: Math.min(maxLeft, Math.max(0, safeLeft)),
		top: Math.min(maxTop, Math.max(0, safeTop)),
	};
}
