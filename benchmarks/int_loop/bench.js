function compute(n) {
  let acc = 1;
  for (let i = 1; i <= n; i++) {
    acc = (acc * 16807) % 2147483647;
  }
  return acc;
}

console.log(compute(20000000));
