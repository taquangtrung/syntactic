import { gql } from "@apollo/client";

const POINTS = gql`
  query Points($kind: Kind) {
    points(kind: $kind) {
      id
      x
    }
  }
`;

/* GraphQL in a comment marker */
const other = /* GraphQL */ `
  fragment Coordinates on Point { x y }
`;

export function count(items) {
  return items.filter((item) => item.x > 0).length;
}
