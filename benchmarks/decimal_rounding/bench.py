from decimal import Decimal, ROUND_HALF_EVEN

def run_installments(n: int) -> Decimal:
    total = Decimal("0.00")
    amount = Decimal("10.00")
    three = Decimal("3")
    step = Decimal("0.07")
    q = Decimal("0.01")
    for _ in range(n):
        installment = (amount / three).quantize(q, rounding=ROUND_HALF_EVEN)
        total += installment
        amount += step
    return total

if __name__ == "__main__":
    print(run_installments(20_000))
