// Concordia Exporter: small JSON helpers shared by the dumps. Our own code, MIT OR Apache-2.0.

#pragma once

#include "CoreMinimal.h"
#include "Dom/JsonObject.h"
#include "Dom/JsonValue.h"

namespace ConcordiaJson
{
	/** An object reference as the bundle writes it: `engine_ref:<path>` for /Engine and /Script content. */
	FString AssetRef(const UObject* Object);

	/** `AssetRef` as a JSON value (null for no object). */
	TSharedRef<FJsonValue> AssetRefValue(const UObject* Object);

	/** [x, y, z]. */
	TSharedRef<FJsonValue> Vector(const FVector& Value);

	/** [x, y, z, w]. */
	TSharedRef<FJsonValue> Quat(const FQuat& Value);

	/** {translation, rotation, scale}, as interchange's IxTrs (cm). */
	TSharedRef<FJsonObject> Transform(const FVector& Location, const FQuat& Rotation, const FVector& Scale);

	/** PascalCase (and bFlag) property names in Python's snake_case. */
	FString SnakeCase(const FString& Name, bool bIsBool);

	/** Every property `Class` declares below `StopAt`, as JSON; object references go to `OutReferences`. */
	TSharedRef<FJsonObject> Properties(const UObject* Object, const UClass* StopAt, TSet<FString>& OutReferences);

	/** Serializes `Object` (condensed; the Python writer makes it canonical). */
	FString Write(const TSharedRef<FJsonObject>& Object);

	/** References as a sorted JSON array. */
	TArray<TSharedPtr<FJsonValue>> SortedStrings(const TSet<FString>& Values);
}
