// Exact scaled BigInt decimal (scale = 4, since JS/TS has no native Decimal type)
function runLedger(n) {
  let balance = 0n;
  let unit = 10n;      // 0.10 (scale 2)
  const taxRate = 18n; // 0.18 (scale 2)
  const step = 1n;     // 0.01 (scale 2)
  for (let i = 1; i <= n; i++) {
    const gross = unit * 100n + unit * taxRate; // scale 4
    balance += gross;
    unit += step;
  }
  const intPart = balance / 10000n;
  const fracPart = (balance % 10000n).toString().padStart(4, "0");
  return `${intPart}.${fracPart}`;
}

console.log(runLedger(50000));
