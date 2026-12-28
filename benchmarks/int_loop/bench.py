def compute(n: int) -> int:
    acc = 1
    for _ in range(n):
        acc = (acc * 16807) % 2147483647
    return acc

if __name__ == "__main__":
    print(compute(20_000_000))
