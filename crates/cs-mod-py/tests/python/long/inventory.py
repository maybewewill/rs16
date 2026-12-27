"""A shop with items, a cart, discounts and a printed receipt."""
from __future__ import annotations

from collections import defaultdict
from dataclasses import dataclass, field
from enum import Enum, auto
from typing import Iterator, Optional


class Category(Enum):
    PISTOL = auto()
    RIFLE = auto()
    GEAR = auto()

    def __str__(self) -> str:
        return self.name.lower()


class ShopError(Exception):
    """Base class of what can go wrong here."""


class NotEnoughMoney(ShopError):
    def __init__(self, need: int, have: int) -> None:
        super().__init__(f"need ${need:,}, have ${have:,}")
        self.missing = need - have


class OutOfStock(ShopError):
    pass


@dataclass(frozen=True, order=True)
class Item:
    price: int
    name: str = field(compare=False)
    category: Category = field(compare=False)
    tags: tuple[str, ...] = field(default=(), compare=False, repr=False)

    def discounted(self, percent: float) -> Item:
        return Item(int(self.price * (1 - percent / 100)), self.name, self.category, self.tags)


@dataclass
class Shop:
    stock: dict[str, int] = field(default_factory=dict)
    items: dict[str, Item] = field(default_factory=dict)
    sold: defaultdict[str, int] = field(default_factory=lambda: defaultdict(int))

    def add(self, item: Item, count: int = 1) -> Shop:
        self.items[item.name] = item
        self.stock[item.name] = self.stock.get(item.name, 0) + count
        return self

    def by_category(self, category: Category) -> Iterator[Item]:
        yield from sorted(i for i in self.items.values() if i.category is category)

    def buy(self, name: str, money: int) -> int:
        item = self.items.get(name)
        if item is None:
            raise ShopError(f"no such item: {name!r}")
        if not self.stock[name]:
            raise OutOfStock(name)
        if money < item.price:
            raise NotEnoughMoney(item.price, money)
        self.stock[name] -= 1
        self.sold[name] += 1
        return money - item.price

    def cheapest(self) -> Optional[Item]:
        return min(self.items.values(), default=None)


def main() -> None:
    shop = Shop()
    print("cheapest of nothing:", shop.cheapest())
    (shop.add(Item(400, "glock", Category.PISTOL), 2)
         .add(Item(2500, "ak47", Category.RIFLE, ("T", "loud")))
         .add(Item(3100, "m4a1", Category.RIFLE, ("CT",)), 3)
         .add(Item(650, "vest", Category.GEAR)))
    print(shop.cheapest())
    for category in Category:
        names = ", ".join(f"{i.name} (${i.price})" for i in shop.by_category(category))
        print(f"{str(category):<8}| {names}")
    money = 6000
    for wish in ["ak47", "ak47", "m4a1", "bazooka", "vest", "glock"]:
        try:
            money = shop.buy(wish, money)
        except NotEnoughMoney as e:
            print(f"  {wish}: {e} (missing {e.missing})")
        except OutOfStock as e:
            print(f"  {wish}: {e} is sold out")
        except ShopError as e:
            print(f"  error: {e}")
        else:
            print(f"  bought {wish}, {money} left")
        finally:
            shop.stock = {k: v for k, v in shop.stock.items()}
    print(dict(shop.sold), shop.stock)
    print(shop.items["ak47"].discounted(12.5), hash(shop.items["ak47"]) == hash(Item(2500, "x", Category.GEAR)))
    total = sum(shop.items[n].price * c for n, c in shop.sold.items())
    print(f"{'total':>10}: {total:>8,.2f}\n{'=' * 20}")


main()
