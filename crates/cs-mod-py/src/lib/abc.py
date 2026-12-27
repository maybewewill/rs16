"""The module `abc`."""


def abstractmethod(funcobj):
    funcobj.__isabstractmethod__ = True
    return funcobj


class ABCMeta(type):
    def register(cls, subclass):
        """Makes `isinstance` and `issubclass` say yes for a class that is not derived from this."""
        if not isinstance(subclass, type):
            raise TypeError("Can only register classes")
        if "_registered" not in cls.__dict__:
            cls._registered = []
        cls._registered.append(subclass)
        return subclass

    def __instancecheck__(cls, instance):
        return cls.__subclasscheck__(type(instance))

    def __subclasscheck__(cls, subclass):
        if cls in subclass.__mro__:
            return True
        answer = cls.__subclasshook__(subclass)
        if answer is not NotImplemented:
            return bool(answer)
        for one in cls.__dict__.get("_registered", ()):
            if issubclass(subclass, one):
                return True
        for one in type.__subclasses__(cls):
            if issubclass(subclass, one):
                return True
        return False


class ABC(metaclass=ABCMeta):
    __slots__ = ()


def abstractproperty(func):
    return property(abstractmethod(func))


def abstractclassmethod(func):
    return classmethod(abstractmethod(func))


def abstractstaticmethod(func):
    return staticmethod(abstractmethod(func))
