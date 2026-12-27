import type { DemoStory } from "../../demo/data";

/** Cover art carried over from prototypes/*.html (ART: mountain/wave/stars/city). */
export function CoverArt({ story }: { story: Pick<DemoStory, "slug" | "art" | "c1" | "c2"> }) {
  const { art, c1, c2 } = story;
  const gid = `g-${story.slug}`;
  return (
    <svg className="art" viewBox="0 0 200 300" preserveAspectRatio="none" aria-hidden="true">
      {art === "mountain" && (
        <>
          <defs>
            <linearGradient id={gid} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor={c2} />
              <stop offset="1" stopColor={c1} />
            </linearGradient>
          </defs>
          <rect width="200" height="300" fill={`url(#${gid})`} />
          <circle cx="150" cy="58" r="24" fill="#F3E3B0" opacity=".92" />
          <path d="M0,210 L55,120 L95,180 L140,95 L200,185 L200,300 L0,300Z" fill="#000" opacity=".28" />
          <path d="M0,250 L70,175 L125,235 L175,180 L200,215 L200,300 L0,300Z" fill="#000" opacity=".38" />
        </>
      )}
      {art === "wave" && (
        <>
          <rect width="200" height="300" fill={c1} />
          <circle cx="52" cy="56" r="22" fill="#F3E3B0" opacity=".9" />
          {[0, 1, 2, 3, 4].map((i) => (
            <path
              key={i}
              d={`M-10,${150 + i * 30} Q50,${125 + i * 30} 100,${150 + i * 30} T210,${150 + i * 30} L210,300 L-10,300Z`}
              fill={c2}
              opacity={0.25 + i * 0.15}
            />
          ))}
        </>
      )}
      {art === "stars" && (
        <>
          <rect width="200" height="300" fill={c1} />
          {Array.from({ length: 36 }, (_, i) => (
            <circle
              key={i}
              cx={(i * 53) % 200}
              cy={(i * 37) % 190}
              r={1 + (i % 3) * 0.7}
              fill="#F3E3B0"
              opacity={0.35 + (i % 5) * 0.13}
            />
          ))}
          <circle cx="142" cy="66" r="27" fill="#F3E3B0" />
          <circle cx="130" cy="58" r="24" fill={c1} />
          <path d="M0,245 L60,180 L115,235 L160,195 L200,235 L200,300 L0,300Z" fill="#000" opacity=".4" />
        </>
      )}
      {art === "city" && (
        <>
          <rect width="200" height="300" fill={c1} />
          <circle cx="158" cy="50" r="20" fill="#F3E3B0" opacity=".9" />
          {([[8, 120, 34], [48, 80, 30], [84, 140, 36], [126, 95, 30], [160, 130, 34]] as const).map(
            ([x, y, w]) => (
              <rect key={x} x={x} y={y} width={w} height={300 - y} fill="#000" opacity=".42" />
            ),
          )}
          {Array.from({ length: 26 }, (_, i) => (
            <rect
              key={i}
              x={12 + ((i * 29) % 180)}
              y={110 + ((i * 41) % 150)}
              width="5"
              height="7"
              fill="#E8C766"
              opacity={0.5 + (i % 4) * 0.12}
            />
          ))}
        </>
      )}
    </svg>
  );
}

/** The cover block with title/author printed on it, as in the prototypes. */
export function Cover({ story }: { story: DemoStory }) {
  return (
    <div className="cover">
      <CoverArt story={story} />
      <div className="ct">
        <small>{story.genre}</small>
        <h3>{story.title}</h3>
        <span>{story.author}</span>
      </div>
    </div>
  );
}
