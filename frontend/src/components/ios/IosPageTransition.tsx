'use client';

import React, { useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { animate, AnimatePresence, motion, PanInfo, useMotionValue, useTransform } from 'framer-motion';
import { LayoutRouterContext } from 'next/dist/shared/lib/app-router-context.shared-runtime';
import { haptic } from '@/lib/haptics';
import { HOME_ACTIVATED_EVENT } from '@/lib/homeEvents';

/**
 * iOS-style navigation transitions for the iPhone shell: a deeper route pushes in from
 * the right over a page that slides back a third of the way (and dims), a shallower one
 * pops the other way, and routes at the same depth cross-fade. Reduce Motion is handled
 * by the shell's `MotionConfig reducedMotion="user"`, which turns transforms into
 * instant changes.
 *
 * Every page lives in its own absolutely positioned layer that is also its scroller, so
 * the outgoing page keeps its scroll position while it animates away.
 *
 * Home is the exception: it stays mounted under whatever is pushed over it. Remounting it on
 * every Back was a long main-thread stall (an empty list for a beat after the slide), and an
 * edge swipe had nothing to reveal. Its layer is the bottom of the stack, slides back a third
 * as a page covers it, follows the finger during an edge swipe, and is hidden once covered.
 */

// UIKit's push curve. Transitions animate a `transform` string (not `x`) so framer hands them
// to the browser's compositor (WAAPI) and they keep running while the new page mounts.
const EASE = [0.32, 0.72, 0, 1] as const;
const DURATION = 0.26;
const PARALLAX = '-28%';

/**
 * How deep a route sits in the back stack: Home 0, a screen 1, a Settings page 2. The Settings
 * list (`/settings`) is a sheet the screen presents, not a page pushed from the right, so it
 * sits at Home's depth: it cross-fades while its own sheet rises, and has no edge swipe.
 */
export function routeDepth(pathname: string): number {
  if (pathname === '/' || pathname === '/settings') return 0;
  if (pathname.startsWith('/settings/')) return 2;
  return 1;
}

/** Settings is a drawer over Home: the page behind it stays visible and the drawer animates itself. */
const isOverlayRoute = (pathname: string) => pathname === '/settings';

/**
 * App Router unmounts the old page the moment the URL changes, which would leave nothing
 * to animate out. Freezing the router context a layer was mounted with keeps the old page
 * rendering its own route until AnimatePresence removes it.
 */
function FrozenRoute({ children }: { children: React.ReactNode }) {
  const context = useContext(LayoutRouterContext);
  const frozen = useRef(context).current;
  return <LayoutRouterContext.Provider value={frozen}>{children}</LayoutRouterContext.Provider>;
}

/**
 * Home's route context while Home is the current page, the last one it had otherwise: the
 * persistent layer keeps rendering Home after the URL has moved on (see FrozenRoute).
 */
function KeptRoute({ live, children }: { live: boolean; children: React.ReactNode }) {
  const context = useContext(LayoutRouterContext);
  const last = useRef(context);
  if (live) last.current = context;
  return <LayoutRouterContext.Provider value={last.current}>{children}</LayoutRouterContext.Provider>;
}

/** Marks the shell `.navigating` while a page slides, so glass can drop its blur (see globals.css). */
function useNavigatingFlag(pathname: string) {
  const first = useRef(true);
  useLayoutEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    const shell = document.querySelector('.ios-shell');
    if (!shell) return;
    shell.classList.add('navigating');
    const timer = setTimeout(() => shell.classList.remove('navigating'), DURATION * 1000 + 80);
    return () => {
      clearTimeout(timer);
      shell.classList.remove('navigating');
    };
  }, [pathname]);
}

interface Custom {
  dir: number;
  instant: boolean;
}

const tween = (c: Custom) => (c.instant ? { duration: 0 } : { duration: DURATION, ease: EASE });

const variants = {
  enter: (c: Custom) => ({
    transform: c.dir > 0 ? 'translateX(100%)' : c.dir < 0 ? `translateX(${PARALLAX})` : 'translateX(0%)',
    opacity: c.dir === 0 && !c.instant ? 0 : 1,
  }),
  center: (c: Custom) => ({ transform: 'translateX(0%)', opacity: 1, transition: tween(c) }),
  exit: (c: Custom) => ({
    transform: c.dir > 0 ? `translateX(${PARALLAX})` : c.dir < 0 ? 'translateX(100%)' : 'translateX(0%)',
    opacity: c.dir === 0 && !c.instant ? 0 : 1,
    transition: tween(c),
  }),
};

/** Scroll offsets of pages that were left, by route, so Back returns to where you were. */
const scrollMemory = new Map<string, number>();

/** Pages whose scroller is not the layer itself (Home) mark it with `data-scroll-keep`. */
function PageLayer({
  children,
  chrome,
  custom,
  scrollable,
  paddingBottom,
  restore,
  overlay,
}: {
  children: React.ReactNode;
  chrome?: React.ReactNode;
  custom: Custom;
  /** Transparent: the screen behind shows through (the Settings drawer). */
  overlay: boolean;
  scrollable: boolean;
  paddingBottom?: string;
  restore: boolean;
}) {
  const layerRef = useRef<HTMLDivElement>(null);

  // Mounting the new page is main-thread work, and the slide cannot start until the first
  // commit is done. So a page that slides in commits its (empty) layer first, and its
  // content two frames later, by which time the compositor is already moving it.
  const slidesIn = custom.dir !== 0 && !custom.instant;
  const [mounted, setMounted] = useState(!slidesIn);
  useEffect(() => {
    if (mounted) return;
    let second = 0;
    const first = requestAnimationFrame(() => {
      second = requestAnimationFrame(() => setMounted(true));
    });
    return () => {
      cancelAnimationFrame(first);
      cancelAnimationFrame(second);
    };
  }, [mounted]);

  useLayoutEffect(() => {
    const layer = layerRef.current;
    if (!layer) return;
    const key = window.location.pathname + window.location.search;
    const scroller = () => (scrollable ? layer : layer.querySelector<HTMLElement>('[data-scroll-keep]'));

    // Content (Home's list) can arrive a frame or two after mount; retry briefly so the
    // offset is not clamped to an empty page.
    let frames = 0;
    let raf = 0;
    const saved = scrollMemory.get(key);
    const restoreScroll = () => {
      const el = scroller();
      if (el && saved) el.scrollTop = saved;
      if ((!el || !saved || el.scrollTop < saved) && frames++ < 20) raf = requestAnimationFrame(restoreScroll);
    };
    if (restore && saved) restoreScroll();

    const onScroll = (e: Event) => {
      const el = scroller();
      if (el && e.target === el) scrollMemory.set(key, el.scrollTop);
    };
    layer.addEventListener('scroll', onScroll, { capture: true, passive: true });
    return () => {
      cancelAnimationFrame(raf);
      layer.removeEventListener('scroll', onScroll, { capture: true });
    };
    // Mount only: the layer belongs to one route.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <motion.div
      ref={layerRef}
      custom={custom}
      variants={variants}
      initial="enter"
      animate="center"
      exit="exit"
      className={`pointer-events-auto absolute inset-0 flex flex-col ${overlay ? '' : 'bg-page'} ${scrollable ? 'overflow-y-auto overflow-x-hidden overscroll-contain' : 'overflow-hidden'}`}
      style={{ paddingBottom, willChange: 'transform' }}
    >
      {/* The push's edge shadow: a blurred box-shadow on a full-screen layer is repainted every
          frame, so this is a flat gradient that only shows while a page slides (`.navigating`). */}
      <div aria-hidden className="page-edge pointer-events-none absolute inset-y-0 left-0 z-10 w-3" />
      {chrome}
      {mounted && <FrozenRoute>{children}</FrozenRoute>}
      {/* Dims the page that a push covers: an opacity fade composites on the GPU, a filter does not. */}
      <motion.div
        aria-hidden
        className="pointer-events-none absolute inset-0"
        style={{ backgroundColor: '#000' }}
        variants={dim}
        transition={{ duration: DURATION, ease: EASE }}
      />
    </motion.div>
  );
}

const dim = {
  enter: { opacity: 0 },
  center: { opacity: 0 },
  exit: (c: Custom) => ({ opacity: c.dir > 0 ? 0.3 : 0 }),
};

interface Props {
  pathname: string;
  children: React.ReactNode;
  /** Layer is a vertical scroller (false for Home and full-bleed screens, which scroll inside). */
  scrollable: boolean;
  paddingBottom?: string;
  /** Drawn inside a page's layer, so it travels with the page (the top bar of Import, Speakers). */
  chrome?: React.ReactNode;
  /** Home's header and glow: they ride in Home's own layer, so they slide with it. */
  homeChrome?: React.ReactNode;
}

export function IosPageTransition({ pathname, children, scrollable, paddingBottom, chrome, homeChrome }: Props) {
  const router = useRouter();
  const depth = routeDepth(pathname);
  const atHome = pathname === '/';
  useNavigatingFlag(pathname);
  const previous = useRef({ pathname, depth });
  // Derived during render and only changed with the route, so the exiting layer
  // (re-rendered once more by AnimatePresence through `custom`) agrees with the entering one.
  const custom = useRef<Custom>({ dir: 0, instant: false });
  // A completed edge swipe has already animated the page away: the route change that
  // follows must not animate again.
  const instantNext = useRef(false);
  if (previous.current.pathname !== pathname) {
    custom.current = {
      dir: Math.sign(depth - previous.current.depth),
      instant: instantNext.current || isOverlayRoute(pathname) || isOverlayRoute(previous.current.pathname),
    };
    instantNext.current = false;
    previous.current = { pathname, depth };
  }

  // Home's page element, kept from the last time it was current. A deep link can start
  // elsewhere, so the layer exists from the first visit to `/`.
  const homeContent = useRef<React.ReactNode>(null);
  const visitedHome = useRef(false);
  if (atHome) {
    homeContent.current = children;
    visitedHome.current = true;
  }
  // Home slides back only under a pushed page; Settings (depth 0) is a sheet over it.
  const covered = !atHome && depth > 0;
  const [homeSettled, setHomeSettled] = useState(false);
  useLayoutEffect(() => {
    if (!covered) setHomeSettled(false);
  }, [covered]);

  const firstRoute = useRef(true);
  useEffect(() => {
    if (firstRoute.current) {
      firstRoute.current = false;
      return;
    }
    if (atHome) window.dispatchEvent(new Event(HOME_ACTIVATED_EVENT));
  }, [atHome]);

  // Edge swipe back (below Home): the top page follows the finger, Home under it comes forward
  // from its parallax offset; a far or fast enough release slides it off and goes back.
  const dragX = useMotionValue(0);
  const homeDragX = useTransform(dragX, (v) => v * 0.28);
  const homeDim = useTransform(dragX, (v) => 1 - Math.min(1, v / Math.max(1, typeof window === 'undefined' ? 1 : window.innerWidth)));
  const canSwipeBack = depth > 0 && !atHome;
  // The route has changed by the time this runs, so the page that was dragged is already
  // sliding out on its own (instant) and the offsets go back to rest in the same commit.
  useLayoutEffect(() => {
    dragX.set(0);
  }, [pathname, dragX]);

  const onPanEnd = (_: PointerEvent, info: PanInfo) => {
    const width = window.innerWidth;
    if (info.offset.x > width * 0.35 || info.velocity.x > 600) {
      haptic('light');
      animate(dragX, width, { duration: 0.18, ease: 'easeOut' }).then(() => {
        instantNext.current = true;
        router.back();
      });
    } else {
      animate(dragX, 0, { type: 'spring', stiffness: 500, damping: 40 }).then(() => setHomeSettled(true));
    }
  };

  return (
    <>
      {visitedHome.current && (
        <motion.div
          className="absolute inset-0"
          initial={false}
          animate={{ transform: covered ? `translateX(${PARALLAX})` : 'translateX(0%)' }}
          transition={custom.current.instant ? { duration: 0 } : { duration: DURATION, ease: EASE }}
          onAnimationComplete={() => {
            if (covered) setHomeSettled(true);
          }}
          style={{ willChange: 'transform', visibility: covered && homeSettled ? 'hidden' : 'visible' }}
          aria-hidden={!atHome}
        >
          <motion.div
            className="absolute inset-0 flex flex-col overflow-hidden bg-page"
            style={{ x: homeDragX }}
          >
            <div aria-hidden className="page-edge pointer-events-none absolute inset-y-0 left-0 z-10 w-3" />
            {homeChrome}
            <KeptRoute live={atHome}>{homeContent.current}</KeptRoute>
            {/* Dims Home while a page covers it, like the page a push covers; an edge swipe
                lifts the dim with the finger (the outer layer's opacity multiplies the inner). */}
            <motion.div aria-hidden className="pointer-events-none absolute inset-0" style={{ opacity: homeDim }}>
              <motion.div
                className="absolute inset-0"
                style={{ backgroundColor: '#000' }}
                initial={false}
                animate={{ opacity: covered ? 0.3 : 0 }}
                transition={{ duration: DURATION, ease: EASE }}
              />
            </motion.div>
          </motion.div>
        </motion.div>
      )}
      <motion.div className="absolute inset-0 pointer-events-none" style={{ x: dragX }}>
        <AnimatePresence initial={false} custom={custom.current}>
          {!atHome && (
            <PageLayer
              key={pathname}
              custom={custom.current}
              scrollable={scrollable}
              paddingBottom={paddingBottom}
              chrome={chrome}
              restore={custom.current.dir < 0}
              overlay={isOverlayRoute(pathname)}
            >
              {children}
            </PageLayer>
          )}
        </AnimatePresence>
      </motion.div>
      {canSwipeBack && (
        <motion.div
          aria-hidden
          className="absolute inset-y-0 left-0 z-50 w-5"
          style={{ touchAction: 'pan-y' }}
          onPanStart={() => setHomeSettled(false)}
          onPan={(_, info) => dragX.set(Math.max(0, info.offset.x))}
          onPanEnd={onPanEnd}
        />
      )}
    </>
  );
}
