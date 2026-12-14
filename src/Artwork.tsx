// The three printed motifs share a 160 × 130 view box and inherit the card ink.
export function Artwork({ index }: { index: number }) {
  const ink = "currentColor";
  const paper = "var(--paper)";
  return (
    <svg className="art" viewBox="0 0 160 130" aria-hidden="true" fill="none">
      {index === 0 ? (
        <g transform="translate(85 66) rotate(-25)">
          {Array.from({ length: 12 }, (_, i) => (
            <g
              key={i}
              transform={"translate(" + (i - 6) * 5 + " " + (i - 6) * -2 + ")"}
            >
              <rect
                x="-34"
                y="-37"
                width="79"
                height="74"
                rx="18"
                stroke={ink}
                strokeWidth="2.3"
                fill={i === 11 ? ink : paper}
              />
            </g>
          ))}
          <path
            d="M13 -21 l13 12 -13 12 M31 3 h15"
            stroke={paper}
            strokeWidth="5"
            strokeLinejoin="round"
            strokeLinecap="round"
          />
        </g>
      ) : index === 1 ? (
        <g transform="translate(92 64) rotate(-17)">
          {Array.from({ length: 18 }, (_, i) => (
            <g key={i} transform={"rotate(" + i * 20 + ")"}>
              <path
                d="M0 0 Q-12 -27 -34 -48 Q-16 -63 0 -61 Q-7 -34 0 0"
                stroke={ink}
                strokeWidth="1.5"
                fill={ink}
              />
              <path
                d="M-5 -22 Q-9 -39 -24 -53"
                stroke={paper}
                strokeWidth="1.5"
              />
            </g>
          ))}
          <circle r="13" fill={paper} stroke={ink} strokeWidth="3" />
          <circle r="6" fill={ink} />
        </g>
      ) : (
        <g
          stroke={ink}
          strokeWidth="2.2"
          transform="translate(89 68) rotate(25)"
        >
          <circle r="51" fill={paper} />
          {[13, 27, 40, 48].map((x) => (
            <ellipse key={x} rx={x} ry="51" />
          ))}
          {[-40, -27, -13, 0, 13, 27, 40].map((y) => {
            const x = Math.sqrt(51 * 51 - y * y);
            return (
              <path
                key={y}
                d={
                  "M-" +
                  x +
                  " " +
                  y +
                  " Q0 " +
                  (y + 16 * (1 - (y * y) / 2601)) +
                  " " +
                  x +
                  " " +
                  y
                }
              />
            );
          })}
          <path
            d="M-51 -6 C-111 -18 -60 34 21 16 S78 -20 51 -15"
            strokeWidth="5"
            strokeLinecap="round"
            transform="rotate(-46)"
          />
          <circle cx="8" cy="-51" r="8" fill={ink} stroke={paper} />
        </g>
      )}
    </svg>
  );
}
