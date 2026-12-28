from decimal import Decimal

def run_ledger(n: int) -> Decimal:
    balance = Decimal("0.0000")
    unit = Decimal("0.10")
    tax_rate = Decimal("0.18")
    step = Decimal("0.01")
    for _ in range(n):
        gross = unit + unit * tax_rate
        balance += gross
        unit += step
    return balance

if __name__ == "__main__":
    print(run_ledger(50_000))
