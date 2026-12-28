// Exact scaled BigInt division by 3 with HALF_EVEN banker's rounding (scale = 2)
function div3HalfEven(scaledAmount) {
  const q = scaledAmount / 3n;
  const r = scaledAmount % 3n;
  const twiceR = r * 2n;
  if (twiceR > 3n || (twiceR === 3n && (q & 1n) === 1n)) {
    return q + 1n;
  }
  return q;
}

function runInstallments(n) {
  let total = 0n;
  let amount = 1000n; // 10.00
  for (let i = 1; i <= n; i++) {
    total += div3HalfEven(amount);
    amount += 7n; // +0.07
  }
  const intPart = total / 100n;
  const fracPart = (total % 100n).toString().padStart(2, "0");
  return `${intPart}.${fracPart}`;
}

console.log(runInstallments(20000));
