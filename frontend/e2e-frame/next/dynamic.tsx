/** Stand-in for `next/dynamic`: loads the part in the browser. Protected (ADR-048): do not edit. */
import { lazy, Suspense, type ComponentType, type ReactNode } from "react";

type Loaded<P> = ComponentType<P> | { default: ComponentType<P> };

export default function dynamic<P extends object>(load: () => Promise<Loaded<P>>, options?: { loading?: () => ReactNode }) {
  const Part = lazy(async () => {
    const loaded = await load();
    return "default" in loaded ? loaded : { default: loaded };
  }) as unknown as ComponentType<P>;
  return function Dynamic(props: P) {
    return (
      <Suspense fallback={options?.loading?.() ?? null}>
        <Part {...props} />
      </Suspense>
    );
  };
}
